import { test, expect, type Locator, type Page } from '@playwright/test';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { withFieldHost } from './field-host.ts';
import type { AssetRef, Physical, Query } from './messages.ts';
import {
  CALLS,
  currentPlace,
  details,
  expandRow,
  findField,
  holdReads,
  openFind,
  openSavedView,
  placeName,
  resourceTree,
  rowsOf,
  treeEntry,
  treeRow,
} from './navigation.ts';
import { sentRequest, textField, workspaceClient } from './workspace-client.ts';

const DESKTOP = { width: 1440, height: 900 };
const PHONE = { width: 390, height: 844 };

const matches = (page: Page) =>
  page.getByRole('tree', { name: 'Resources found in the tree', exact: true });

/** The levels that the tree reads and the lists that the page reads, by the asset they start at. */
function watchReads(page: Page) {
  const levels: string[] = [];
  const lists: string[] = [];
  page.on('request', (request) => {
    if (!request.url().endsWith('.Workspace/Call')) return;
    const { command } = sentRequest(request);
    if (command.oneofKind === 'browse') levels.push(command.browse.query?.focus?.assetId ?? '');
    if (command.oneofKind === 'query') lists.push(command.query.focus?.assetId ?? '');
  });
  return { levels, lists };
}

/** A rack with a chassis of occupied slots; every card has ports with the same labels. */
async function denseChassis(url: string, slotCount = 6, portCount = 32) {
  const client = workspaceClient(url);
  const { m, rpc, create } = client;
  const physical = async (action: Physical['action']) =>
    (await rpc({ oneofKind: 'physical', physical: m.Physical.create({ action }) })).physical;
  const position = async (
    owner: AssetRef,
    structuralKey: string,
    name: string,
    componentKind: number,
  ) => {
    const view = await physical({
      oneofKind: 'position',
      position: m.PhysicalPositionEdit.create({ owner, structuralKey, name, componentKind }),
    });
    return view.positions[0].target;
  };
  /** Records a part in a position, in place of the one that is there. */
  const install = async (into: AssetRef, replacement: AssetRef, previous?: AssetRef) => {
    const binding =
      previous &&
      (
        await client.read({ oneofKind: 'read', read: m.Read.create({ target: into }) })
      ).detail.relations.find(
        ({ kind, from }) =>
          kind === m.RelationKind.INSTALLED_IN && from.assetId === previous.assetId,
      );
    const { plan } = await physical({
      oneofKind: 'save',
      save: m.PhysicalSave.create({
        plan: {
          name: 'Recorded inspection',
          steps: [
            {
              action: {
                oneofKind: 'replacement',
                replacement: m.PhysicalReplacement.create({
                  position: into,
                  replacement,
                  ...(previous &&
                    binding && {
                      previous,
                      previousBinding: binding.relationId,
                      previousRevision: binding.revision,
                    }),
                }),
              },
            },
          ],
        },
      }),
    });
    await physical({
      oneofKind: 'complete',
      complete: m.PhysicalCompletion.create({
        plan: { id: plan.id, revision: plan.revision },
        actualState: true,
        discrepancy: 'Recorded by hand',
        completedSteps: [0],
      }),
    });
  };
  const card = async (name: string) => {
    const part = await create(m.AssetKind.PHYSICAL_COMPONENT, name);
    const ports: AssetRef[] = [];
    for (let port = 1; port <= portCount; port++)
      ports.push(await create(m.AssetKind.PORT, String(port).padStart(2, '0'), part));
    return { part, ports };
  };
  const rack = await create(m.AssetKind.RACK, 'R07');
  const chassis = await create(m.AssetKind.DEVICE, 'Core chassis', rack);
  const slots: AssetRef[] = [];
  const cards: Awaited<ReturnType<typeof card>>[] = [];
  for (let slot = 1; slot <= slotCount; slot++) {
    slots.push(
      await position(chassis, `slot-${slot}`, `Slot ${slot}`, m.PhysicalComponentKind.LINE_CARD),
    );
    cards.push(await card(`LC-0${slot}`));
    await install(slots[slot - 1], cards[slot - 1].part);
  }
  // The last port but one of the last card is the only one with an optic.
  const receptacle = await position(
    cards.at(-1)!.ports.at(-2)!,
    'sfp',
    'SFP position',
    m.PhysicalComponentKind.TRANSCEIVER,
  );
  const optic = await create(m.AssetKind.PHYSICAL_COMPONENT, 'Optic A');
  await install(receptacle, optic);
  return { ...client, rack, chassis, slots, cards, install, card };
}

// In a low window the row pushed off the first page waits for its page to be read again.
// Changes made elsewhere in the meantime must not close its branch or take its keyboard mark.
test('an open branch pushed to the next page outlives changes elsewhere', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const devices: AssetRef[] = [];
    for (let at = 0; at < 30; at++)
      devices.push(await create(m.AssetKind.DEVICE, `edge-${String(at).padStart(2, '0')}`));
    await create(m.AssetKind.PORT, 'uplink', devices[24]);
    await page.setViewportSize({ width: DESKTOP.width, height: 560 });
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    const tree = resourceTree(page);
    const last = treeRow(page, 'edge-24');
    await expect(treeRow(page, 'edge-00')).toBeVisible();
    // The last row of the first page.
    await tree.hover();
    await page.mouse.wheel(0, 24 * 32);
    await expandRow(page, 'edge-24');
    await expect(treeRow(page, 'uplink')).toBeVisible();

    await page.mouse.wheel(0, -24 * 32);
    await expect(treeRow(page, 'edge-00')).toBeInViewport();
    await create(m.AssetKind.DEVICE, 'a new first device');
    await expect(treeRow(page, 'a new first device')).toBeVisible();
    // Another device gets its first port, which its row shows by becoming a branch.
    await create(m.AssetKind.PORT, 'console', devices[0]);
    await expect(treeRow(page, 'edge-00')).toHaveAttribute('aria-expanded', 'false');

    await page.mouse.wheel(0, 24 * 32);
    await expect(last).toHaveAttribute('aria-expanded', 'true');
    await expect(treeRow(page, 'uplink')).toBeVisible();
    await expect(tree).toHaveAttribute('aria-activedescendant', (await last.getAttribute('id'))!);
  });
});

/** Moves the keyboard to a row that may still have to be read. */
async function walkTo(page: Page, name: string) {
  const active = resourceTree(page).locator('.resource-row.active');
  await expect(async () => {
    await page.keyboard.press('ArrowDown');
    await expect(active).toHaveAccessibleName(new RegExp(`^${name},`), { timeout: 100 });
  }).toPass({ intervals: [10] });
  return active;
}

test('the way to one port of a dense chassis reads no other card', async ({ page }) => {
  // Six cards repeat the same 32 port labels, and a wide card continues past the first page.
  await withFieldHost(async (url) => {
    const f = await denseChassis(url);
    await page.setViewportSize(DESKTOP);
    const reads = watchReads(page);
    await page.goto(`${url}/#/?view=${f.m.View.HARDWARE}`);
    await expect(treeRow(page, 'R07')).toBeVisible();
    await expect(rowsOf(page)).toHaveCount(1);
    const address = page.url();
    const lists = reads.lists.length;

    await expandRow(page, 'R07');
    await expect(treeRow(page, 'Core chassis')).toBeVisible();
    await expandRow(page, 'Core chassis');
    for (let slot = 1; slot <= 6; slot++)
      await expect(treeRow(page, `Slot ${slot}`)).toContainText(`LC-0${slot}`);
    expect(page.url()).toBe(address);
    expect(reads.lists).toHaveLength(lists);
    expect(reads.levels).toEqual(['', f.rack.assetId, f.chassis.assetId]);

    await expandRow(page, 'Slot 6');
    await treeRow(page, 'LC-06').click();
    await expect(currentPlace(page).locator('[aria-current]')).toHaveText('LC-06');
    await expect(currentPlace(page)).toContainText('Core chassis');
    await expect(rowsOf(page)).toHaveCount(25);
    // The label opens the contents; its own card is one action away.
    await expect(details(page)).toHaveCount(0);

    await expandRow(page, 'LC-06');
    await resourceTree(page).focus();
    const port = await walkTo(page, '31');
    await expect(port).toHaveAttribute('aria-level', '5');
    const cards = f.cards.slice(0, 5).map(({ part }) => part.assetId);
    expect(reads.levels.filter((id) => cards.includes(id))).toEqual([]);
    expect(reads.levels.filter((id) => id === f.cards[5].part.assetId).length).toBeLessThan(4);

    await page.keyboard.press('ArrowRight');
    await expect(treeRow(page, 'SFP position')).toContainText('Optic A');
    await page.keyboard.press('Enter');
    await expect(currentPlace(page).locator('[aria-current]')).toHaveText('31');
    await page.goBack();
    await expect(currentPlace(page).locator('[aria-current]')).toHaveText('LC-06');
    await expect(rowsOf(page)).toHaveCount(25);
    await expect(treeRow(page, 'SFP position')).toBeVisible();

    // Its neighbour holds nothing, so one choice leads to its facts.
    await expect(treeRow(page, '30').getByRole('button')).toHaveCount(0);
    await treeRow(page, '30').click();
    await expect(details(page).getByRole('heading', { name: '30', exact: true })).toBeVisible();
    await page.goBack();
    await expect(details(page)).toHaveCount(0);
    await expect(rowsOf(page)).toHaveCount(25);
  });
});

test('Back from a nested inspection returns to the row and the marks of each list', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m } = await denseChassis(url, 1);
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    for (const name of ['R07', 'Core chassis', 'Slot 1']) await expandRow(page, name);
    await treeRow(page, 'LC-01').click();
    await expect(rowsOf(page)).toHaveCount(25);
    await page.getByRole('button', { name: 'Next page →', exact: true }).click();
    await expect(rowsOf(page)).toHaveCount(7);
    const row = (name: string) =>
      rowsOf(page).filter({ has: page.getByRole('button', { name, exact: true }) });
    const named = (name: string) => row(name).getByRole('button', { name, exact: true });
    const mark = row('30').getByRole('checkbox');
    await mark.click();
    await expect(mark).toBeChecked();

    const list = page.url();
    const inspect = async (name: string) => {
      await named(name).click();
      await expect(details(page).getByRole('heading', { name, exact: true })).toBeVisible();
    };
    const contents = async (holder: string, inside: string) => {
      await page.getByRole('button', { name: `Contents of ${holder}`, exact: true }).click();
      await expect(details(page)).toHaveCount(0);
      await expect(named(inside)).toBeVisible();
      // Marks belong to the list in which they were set.
      await expect(rowsOf(page).getByRole('checkbox', { checked: true })).toHaveCount(0);
    };
    await inspect('31');
    await contents('31', 'SFP position');
    await inspect('SFP position');
    await contents('SFP position', 'Optic A');
    await inspect('Optic A');

    await page.goBack();
    await expect(named('Optic A')).toBeFocused();
    await page.goBack();
    await expect(
      details(page).getByRole('heading', { name: 'SFP position', exact: true }),
    ).toBeVisible();
    await page.goBack();
    await expect(named('SFP position')).toBeFocused();
    await page.goBack();
    await expect(details(page).getByRole('heading', { name: '31', exact: true })).toBeVisible();
    await page.goBack();
    await expect(named('31')).toBeFocused();
    expect(page.url()).toBe(list);
    await expect(named('31')).toBeInViewport();
    await expect(mark).toBeChecked();
    await expect(rowsOf(page).getByRole('checkbox', { checked: true })).toHaveCount(1);

    // The same contents chosen from the tree are a new visit, not a return.
    await inspect('31');
    await treeRow(page, 'LC-01').click();
    await expect(details(page)).toHaveCount(0);
    await expect(rowsOf(page)).toHaveCount(25);
    await expect(resourceTree(page)).toBeFocused();
    await expect(rowsOf(page).getByRole('checkbox', { checked: true })).toHaveCount(0);
  });
});

test('Back from a branch of the tree returns to the marks of the former list', async ({ page }) => {
  // A card closed before that must not bring back marks that have been changed since.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    await create(m.AssetKind.DEVICE, 'edge-07', rack);
    await create(m.AssetKind.DEVICE, 'edge-07', await create(m.AssetKind.RACK, 'R08'));
    for (const name of ['spare-01', 'spare-02']) await create(m.AssetKind.DEVICE, name);
    await page.setViewportSize(DESKTOP);
    await page.goto(
      `${url}/#/?view=${m.View.HARDWARE}&kind=${m.AssetKind.DEVICE}&unplaced=1&columns=name`,
    );
    const list = page.url();
    const mark = (name: string) => rowsOf(page).filter({ hasText: name }).getByRole('checkbox');
    const marked = rowsOf(page).getByRole('checkbox', { checked: true });
    const enterRack = async () => {
      await treeRow(page, 'R07').click();
      await expect(placeName(page)).toHaveText('R07');
      await expect(rowsOf(page)).toHaveCount(1);
      await expect(rowsOf(page)).toContainText('edge-07');
      await expect(marked).toHaveCount(0);
    };
    const back = async () => {
      await page.goBack();
      await expect(rowsOf(page)).toHaveCount(2);
      expect(page.url()).toBe(list);
    };
    await mark('spare-01').click();
    await page.getByRole('button', { name: 'spare-01', exact: true }).click();
    await expect(details(page)).toBeVisible();
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await expect(details(page)).toHaveCount(0);
    await expect(mark('spare-01')).toBeChecked();

    await enterRack();
    await back();
    await expect(mark('spare-01')).toBeChecked();
    await expect(marked).toHaveCount(1);

    await mark('spare-01').click();
    await mark('spare-02').click();
    await enterRack();
    await mark('edge-07').click();
    await back();
    await expect(mark('spare-02')).toBeChecked();
    await expect(marked).toHaveCount(1);
    await page.goForward();
    await expect(mark('edge-07')).toBeChecked();
    await expect(marked).toHaveCount(1);
    await back();
    await expect(mark('spare-02')).toBeChecked();
    await expect(marked).toHaveCount(1);

    // The same branch chosen anew is another visit, and each visit keeps its own marks.
    await enterRack();
    await treeRow(page, 'R08').click();
    await expect(placeName(page)).toHaveText('R08');
    await expect(rowsOf(page)).toHaveCount(1);
    await expect(marked).toHaveCount(0);
    await enterRack();
    await mark('edge-07').click();
    await page.goBack();
    await expect(placeName(page)).toHaveText('R08');
    await expect(rowsOf(page)).toHaveCount(1);
    await expect(marked).toHaveCount(0);
    await page.goBack();
    await expect(placeName(page)).toHaveText('R07');
    await expect(rowsOf(page)).toHaveCount(1);
    await expect(marked).toHaveCount(0);
  });
});

/** The rack and its own card use the same query. Each visit can have different marks. */
async function openMarkedRack(page: Page, url: string) {
  const { m, create } = workspaceClient(url);
  const rack = await create(m.AssetKind.RACK, 'R07');
  for (const name of ['edge-07', 'edge-08']) await create(m.AssetKind.DEVICE, name, rack);
  const other = await create(m.AssetKind.RACK, 'R08');
  await create(m.AssetKind.DEVICE, 'edge-07', other);
  await page.setViewportSize(DESKTOP);
  await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
  await treeRow(page, 'R07').click();
  const mark = (name: string) => rowsOf(page).filter({ hasText: name }).getByRole('checkbox');
  await mark('edge-07').click();
  await page.getByRole('button', { name: 'Open card', exact: true }).click();
  await expect(details(page)).toBeVisible();
  await expect(mark('edge-07')).toBeChecked();
  return { mark, other, rack };
}

test('choosing the same rack from its card starts a fresh list', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { mark } = await openMarkedRack(page, url);
    await treeRow(page, 'R07').click();
    await expect(details(page)).toHaveCount(0);
    await expect(mark('edge-07')).not.toBeChecked({ timeout: 5000 });
    await page.goBack();
    await expect(details(page)).toBeVisible();
    await expect(mark('edge-07')).toBeChecked();
  });
});

test('the rack and its own card restore their marks independently on Back and Forward', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { mark } = await openMarkedRack(page, url);
    await mark('edge-07').click();
    await mark('edge-08').click();
    await page.goBack();
    await expect(details(page)).toHaveCount(0);
    await expect(mark('edge-07')).toBeChecked({ timeout: 5000 });
    await expect(mark('edge-08')).not.toBeChecked();
    await page.goForward();
    await expect(details(page)).toBeVisible();
    await expect(mark('edge-07')).not.toBeChecked();
    await expect(mark('edge-08')).toBeChecked();
  });
});

test('clearing marks during Back survives the delayed rack read', async ({ page }) => {
  // An explicit clear supersedes the visit's marks, without changing the card's selection.
  await withFieldHost(async (url) => {
    const { mark, rack } = await openMarkedRack(page, url);
    await mark('edge-07').click();
    await mark('edge-08').click();
    const held = await holdReads(page, 'query', rack);
    try {
      await page.goBack();
      await held.arrived;
      await page
        .getByRole('button', { name: 'Clear selection', exact: true })
        .click({ timeout: 5000 });
    } finally {
      held.release();
    }
    await expect(details(page)).toHaveCount(0);
    await expect(mark('edge-07')).toBeEnabled();
    await expect(mark('edge-07')).not.toBeChecked({ timeout: 3000 });
    await expect(mark('edge-08')).not.toBeChecked();
    await page.goForward();
    await expect(details(page)).toBeVisible();
    await expect(mark('edge-08')).toBeChecked();
    await page.goBack();
    await expect(details(page)).toHaveCount(0);
    await expect(mark('edge-07')).not.toBeChecked();
    await expect(mark('edge-08')).not.toBeChecked();
  });
});

test('leaving a rack card hides its rows while another rack loads', async ({ page }) => {
  // Both racks have an edge-07. The previous row must not be actionable under the new address.
  await withFieldHost(async (url) => {
    const { other } = await openMarkedRack(page, url);
    const held = await holdReads(page, 'query', other);
    try {
      await treeRow(page, 'R08').click();
      await held.arrived;
      await expect(rowsOf(page).first()).toBeHidden({ timeout: 5000 });
      await expect(page.locator('.inventory-results [inert] [data-resource]')).toHaveCount(2);
      await expect(page.locator('.table-meta')).not.toContainText('2 resources');
    } finally {
      held.release();
    }
    await expect(placeName(page)).toHaveText('R08');
    await expect(rowsOf(page)).toHaveCount(1);
    await expect(rowsOf(page).getByRole('button', { name: 'edge-07' })).toBeVisible();
  });
});

for (const size of [DESKTOP, PHONE])
  test(`an empty port opens its card and returns to the filtered list at ${size.width}px`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const rack = await create(m.AssetKind.RACK, 'R07');
      const device = await create(m.AssetKind.DEVICE, 'edge-07', rack);
      const port = await create(m.AssetKind.PORT, 'Gi1/0/24', device);
      await page.setViewportSize(size);
      await page.goto(`${url}/#/?search=edge`);
      await expect(rowsOf(page)).toHaveCount(1);
      const address = page.url();
      const phone = size === PHONE;
      if (phone) await treeEntry(page).click();
      await expandRow(page, 'R07');
      await expandRow(page, 'edge-07');
      await treeRow(page, 'Gi1/0/24').click();
      await expect(
        details(page).getByRole('heading', { name: 'Gi1/0/24', exact: true }),
      ).toBeVisible();
      await page.goBack();
      await expect(details(page)).toHaveCount(0);
      expect(page.url()).toBe(address);
      await expect(rowsOf(page)).toHaveCount(1);
      await expect(page.getByLabel('Search inventory', { exact: true })).toHaveValue('edge');

      // The first thing that is put into it makes it a branch.
      if (!phone) {
        await expect(treeRow(page, 'Gi1/0/24').getByRole('button')).toHaveCount(0);
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'position',
              position: m.PhysicalPositionEdit.create({
                owner: port,
                structuralKey: 'sfp',
                name: 'SFP position',
                componentKind: m.PhysicalComponentKind.TRANSCEIVER,
              }),
            },
          }),
        });
        await expandRow(page, 'Gi1/0/24');
        await expect(treeRow(page, 'SFP position')).toBeVisible();
      }
    });
  });

test('a card opened from the tree shows its place and its way out on a laptop', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const device = await create(m.AssetKind.DEVICE, 'edge-07', rack);
    await create(m.AssetKind.PORT, 'Gi1/0/24', device);
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(url);
    await treeRow(page, 'R07').click();
    await expandRow(page, 'R07');
    await expandRow(page, 'edge-07');
    await treeRow(page, 'Gi1/0/24').click();
    const card = details(page);
    const heading = card.getByRole('heading', { name: 'Gi1/0/24', exact: true });
    await expect(heading).toBeFocused();
    for (const part of [
      heading,
      currentPlace(page),
      card.getByRole('button', { name: 'Close resource details', exact: true }),
    ])
      await expect(part).toBeInViewport({ ratio: 1 });
    await expect(currentPlace(page)).toContainText('edge-07');
    await page.goBack();
    await expect(card).toHaveCount(0);
    await expect(resourceTree(page)).toBeFocused();
    await expect(treeRow(page, 'Gi1/0/24')).toHaveClass(/active/);
  });
});

for (const size of [{ width: 1280, height: 720 }, PHONE])
  test(`equal ports of equal hosts are told apart by their racks at ${size.width}px`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const wanted = { R07: '', R08: '' };
      for (const name of ['R07', 'R08'] as const) {
        const rack = await create(m.AssetKind.RACK, name);
        const device = await create(m.AssetKind.DEVICE, 'edge-07', rack);
        wanted[name] = (await create(m.AssetKind.PORT, 'Gi1/0/24', device)).assetId;
      }
      await page.setViewportSize(size);
      await page.goto(`${url}/#/?search=Gi1/0/24`);
      const list = page.getByRole('region', { name: 'Inventory', exact: true });
      await expect(rowsOf(page)).toHaveCount(2);
      for (const rack of ['R07', 'R08'])
        await expect(
          list.getByRole('button', { name: `Open owner ${rack} / edge-07`, exact: true }),
        ).toHaveCount(1);
      if (size === PHONE) await list.getByRole('button', { name: 'Select', exact: true }).click();
      await expect(
        list.getByRole('checkbox', { name: 'Select Gi1/0/24, R08 / edge-07', exact: true }),
      ).toBeVisible();

      if (size === PHONE) await treeEntry(page).click();
      await (await openFind(page)).fill('Gi1/0/24');
      const port = matches(page).getByRole('treeitem', { name: /R08 \/ edge-07$/ });
      await expect(port).toHaveAccessibleName('Gi1/0/24, port, R08 / edge-07');
      await port.click();
      await expect(page).toHaveURL(new RegExp(`asset=${wanted.R08}`));
      // The rack stays in sight, not behind a menu, so the choice can be checked.
      await expect(details(page)).toBeVisible();
      await expect(
        currentPlace(page).getByRole('button', { name: 'R08', exact: true }),
      ).toBeVisible();
    });
  });

for (const size of [{ width: 1280, height: 720 }, PHONE]) {
  test(`equal hosts of one rack are told apart by their words at ${size.width}px`, async ({
    page,
  }) => {
    // The descriptions begin alike, so cutting their ends off would make them equal.
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const rack = await create(m.AssetKind.RACK, 'R07');
      const ports: Record<string, string> = {};
      const shared = 'Access layer of the northern machine hall, second row,';
      for (const place of ['Upper', 'Lower']) {
        const { mutation } = await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.DEVICE,
            parent: rack,
            changes: [
              textField('name', 'edge-12'),
              textField('description', `${shared} ${place} switch`),
            ],
          }),
        });
        const device = mutation.targets[0];
        ports[place] = (await create(m.AssetKind.PORT, 'Gi1/0/25', device)).assetId;
      }
      await page.setViewportSize(size);
      await page.goto(url);
      const place = currentPlace(page);
      const port = rowsOf(page).getByRole('button', { name: 'Gi1/0/25', exact: true });
      const phone = size === PHONE;
      for (const [own, other] of [
        ['Lower', 'Upper'],
        ['Upper', 'Lower'],
      ]) {
        if (phone) await treeEntry(page).click();
        await (await openFind(page)).fill('edge-12');
        await matches(page)
          .getByRole('treeitem', { name: new RegExp(`${own} switch`) })
          .click();
        const expectTold = async () => {
          const words = place.getByText(`· …${own} switch`);
          await expect(words).toBeInViewport({ ratio: 1 });
          expect(await words.evaluate((it) => it.scrollWidth <= it.clientWidth)).toBe(true);
          await expect(place).not.toContainText(`${other} switch`);
        };
        await expect(placeName(page)).toHaveText('edge-12');
        await expect(rowsOf(page)).toHaveCount(1);
        await expectTold();
        await port.click();
        await expect(page).toHaveURL(new RegExp(`asset=${ports[own]}`));
        await expect(details(page)).toBeVisible();
        await expect(placeName(page)).toHaveText('Gi1/0/25');
        await expectTold();
        await page.goBack();
        await expect(details(page)).toHaveCount(0);
        await expectTold();
      }

      // Opened by its address the card has nobody to compare with, and still says more.
      await page.reload();
      await expect(place).toContainText(`· ${shared}`);
      // No separator is left alone on a line above the place that it leads to.
      const lone = await place.getByRole('listitem').evaluateAll(
        (items) =>
          items.filter((item) => {
            const inside = [...item.children].map((child) => child.getBoundingClientRect().height);
            return item.getBoundingClientRect().height > Math.max(...inside) + 8;
          }).length,
      );
      expect(lone).toBe(0);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );

      await page.goto(`${url}/#/?search=Gi1/0/25`);
      await expect(rowsOf(page)).toHaveCount(2);
      const list = page.getByRole('region', { name: 'Inventory', exact: true });
      await list.getByRole('button', { name: /^Gi1\/0\/25, .*edge-12 · …Lower switch$/ }).click();
      await expect(page).toHaveURL(new RegExp(`asset=${ports.Lower}`));
      await expect(place).toContainText('edge-12 · …Lower switch');
      if (phone) await treeEntry(page).click();
      await (await openFind(page)).fill('Gi1/0/25');
      await matches(page)
        .getByRole('treeitem', { name: /edge-12 · …Upper switch$/ })
        .click();
      await expect(page).toHaveURL(new RegExp(`asset=${ports.Upper}`));
    });
  });

  test(`equal names keep what the tree told them by at ${size.width}px`, async ({ page }) => {
    // Without it nothing on the opened page says which of the two it is.
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const record = async (kind: number, fields: Record<string, string>, parent?: AssetRef) => {
        const changes = Object.entries(fields).map(([name, text]) => textField(name, text));
        const write = m.Write.create({ kind, changes, ...(parent && { parent }) });
        return (await rpc({ oneofKind: 'write', write }, parent)).mutation.targets[0];
      };
      const domain = await record(m.AssetKind.L2_DOMAIN, { name: 'Applications' });
      const space = await create(m.AssetKind.ADDRESS_SPACE, 'Main space');
      await record(m.AssetKind.PREFIX, { name: 'Applications', cidr: '198.51.100.0/24' }, space);
      // A description that both share does not tell them apart either.
      const described = { name: 'Backbone', description: 'Shared by all halls' };
      await create(m.AssetKind.RACK, 'R07', await record(m.AssetKind.LOCATION, described));
      await create(m.AssetKind.PORT, 'uplink', await record(m.AssetKind.DEVICE, described));
      // Of one kind and without descriptions, only the identity is left.
      const marks: string[] = [];
      for (const port of ['Gi1/0/1', 'Gi1/0/2']) {
        const core = await create(m.AssetKind.DEVICE, 'core');
        await create(m.AssetKind.PORT, port, core);
        marks.push(core.assetId.slice(-8));
      }

      await page.setViewportSize(size);
      await page.goto(url);
      const place = currentPlace(page);
      const enter = async (row: string) => {
        if (size === PHONE) await treeEntry(page).click();
        await resourceTree(page).getByRole('treeitem', { name: row }).click();
      };
      const expectPlace = async (name: string, words: string, all = words) => {
        await expect(placeName(page)).toHaveText(name);
        await expect(place.locator('.place-words')).toHaveText(`· ${words}`);
        await expect(place.locator('.place-words')).toHaveAttribute('title', all);
      };
      const shared = (kind: string) => `${kind} · ${described.description}`;
      await enter('Applications, l2 domain');
      await expect(details(page)).toBeVisible();
      await expectPlace('Applications', 'l2 domain');
      await enter('Applications, prefix');
      await expect(details(page)).toHaveCount(0);
      await expectPlace('Applications', 'prefix');
      await enter('Backbone, location');
      await expectPlace('Backbone', 'location', shared('location'));
      await enter('Backbone, device');
      await expectPlace('Backbone', 'device', shared('device'));
      await rowsOf(page).getByRole('button', { name: 'uplink', exact: true }).click();
      await expectPlace('uplink', 'device', shared('device'));
      for (const mark of marks) {
        await enter(`core, device, ${mark}`);
        await expectPlace('core', mark);
      }
      await page.goBack();
      await expectPlace('core', marks[0]);
      await page.goBack();
      await expectPlace('uplink', 'device', shared('device'));
      for (const kind of ['device', 'location']) {
        await page.goBack();
        await expectPlace('Backbone', kind, shared(kind));
      }
      await page.goBack();
      await expectPlace('Applications', 'prefix');
      await page.goBack();
      await expectPlace('Applications', 'l2 domain');
      await page.goForward();
      await expectPlace('Applications', 'prefix');

      // Once the name is the only one of its kind here, a new choice brings no words along.
      const write = m.Write.create({
        target: domain,
        expected: 1n,
        kind: m.AssetKind.L2_DOMAIN,
        changes: [textField('name', 'Office')],
      });
      await rpc({ oneofKind: 'write', write });
      if (size === PHONE) await treeEntry(page).click();
      await expect(treeRow(page, 'Office')).toBeVisible();
      await resourceTree(page).getByRole('treeitem', { name: 'Applications, prefix' }).click();
      await expect(placeName(page)).toHaveText('Applications');
      await expect(place.locator('.place-words')).toHaveCount(0);
    });
  });

  test(`equal hosts of several selected racks name their rack at ${size.width}px`, async ({
    page,
  }) => {
    // Both racks open into one level, where a tail of an identity would only make one guess.
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const racks: AssetRef[] = [];
      let wanted = '';
      for (const name of ['R07', 'R08']) {
        const rack = await create(m.AssetKind.RACK, name);
        racks.push(rack);
        const device = await create(m.AssetKind.DEVICE, 'edge-07', rack);
        wanted = (await create(m.AssetKind.PORT, 'Gi1/0/24', device)).assetId;
      }
      const scope = racks.map((it) => `scope=${it.assetId}&scopeInc=${it.incarnation}`).join('&');
      await page.setViewportSize(size);
      await page.goto(`${url}/#/?${scope}`);
      // Without a single place the tree has a button of its own beside the roots.
      // Two short names say more than their number, and the way out of them is next to them.
      const place = currentPlace(page);
      const roots = place.getByRole('button', { name: 'Selected scope: R07, R08', exact: true });
      const clear = place.getByRole('button', { name: 'Clear the selected scope', exact: true });
      await expect(roots).toContainText('R07, R08');
      const [named, reset] = [(await roots.boundingBox())!, (await clear.boundingBox())!];
      expect(reset.x - (named.x + named.width)).toBeLessThan(16);
      await roots.focus();
      await page.keyboard.press('Enter');
      const menu = page.locator('.q-menu');
      await expect(menu.getByRole('button', { name: /^R0[78]/ })).toHaveCount(2);
      await page.keyboard.press('Escape');
      await expect(menu).toHaveCount(0);
      if (size === PHONE) await treeEntry(page).click();
      const host = resourceTree(page).getByRole('treeitem', {
        name: 'edge-07, device, R08',
        exact: true,
      });
      await expect(host).toContainText('edge-07 · R08');
      await (await openFind(page)).fill('edge-07');
      await expect(matches(page).getByRole('treeitem')).toHaveCount(2);
      await (await openFind(page)).fill('');
      await host.getByRole('button').click();
      await treeRow(page, 'Gi1/0/24').click();
      await expect(page).toHaveURL(new RegExp(`asset=${wanted}`));
      await expect(details(page)).toBeVisible();
      // The scope stays named inside it, and leaving it shows everything again.
      await expect(roots).toBeVisible();
      await page.goBack();
      await expect(details(page)).toHaveCount(0);
      await clear.click();
      await expect(placeName(page)).toHaveText('All permitted infrastructure');
    });
  });

  // The rack is only a landmark here: the selection stays at the chosen device.
  test(`a card inside a selected device names the rack at ${size.width}px`, async ({ page }) => {
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const site = await create(m.AssetKind.SITE, 'Main site');
      const rack = await create(m.AssetKind.RACK, 'R08', site);
      const device = await create(m.AssetKind.DEVICE, 'edge-07', rack);
      await create(m.AssetKind.PORT, 'Gi1/0/24', device);
      await page.setViewportSize(size);
      await page.goto(`${url}/#/?view=2&scope=${device.assetId}&scopeInc=${device.incarnation}`);
      const place = currentPlace(page);
      const here = placeName(page);
      const expectRack = async () => {
        await expect(place.getByText('R08', { exact: true })).toBeVisible();
        await expect(place.getByRole('button', { name: 'R08', exact: true })).toHaveCount(0);
      };
      await expect(here).toHaveText('edge-07');
      await expectRack();
      await page.getByRole('button', { name: 'Open card', exact: true }).click();
      await expect(details(page)).toBeVisible();
      await expect(here).toHaveText('edge-07');
      await expectRack();
      await page.goBack();
      await expect(details(page)).toHaveCount(0);
      await rowsOf(page).getByRole('button', { name: 'Gi1/0/24', exact: true }).click();
      await expect(details(page)).toBeVisible();
      await expect(here).toHaveText('Gi1/0/24');
      await expectRack();
    });
  });

  test(`the list is searched by the key and by the button at ${size.width}px`, async ({ page }) => {
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      for (const name of ['R07', 'R08']) {
        const rack = await create(m.AssetKind.RACK, name);
        const device = await create(m.AssetKind.DEVICE, 'edge-07', rack);
        await create(m.AssetKind.PORT, 'Gi1/0/24', device);
      }
      await page.setViewportSize(size);
      await page.goto(url);
      const field = page.getByLabel('Search inventory');
      const button = page.getByRole('button', { name: 'Search', exact: true });
      const row = (name: string) => rowsOf(page).getByRole('button', { name, exact: true });
      await expect(row('R07')).toBeVisible();
      for (const search of [() => field.press('Enter'), () => button.click()]) {
        await field.fill('R08');
        await search();
        await expect(row('R07')).toHaveCount(0);
        await expect(row('R08')).toBeVisible();
        await field.fill('Gi1/0/24');
        await search();
        await expect(row('R08')).toHaveCount(0);
        await expect(rowsOf(page)).toHaveCount(2);
        await field.fill('');
        await search();
        await expect(row('R07')).toBeVisible();
        await expect(row('R08')).toBeVisible();
      }
    });
  });
}

test('the title and the actions never cover each other', async ({ page }) => {
  // The tree takes its width from the page, whose own width is all that counts for the header.
  await withFieldHost(async (url) => {
    const { m } = workspaceClient(url);
    await page.setViewportSize({ width: 1280, height: 720 });
    for (const view of [m.View.OVERVIEW, m.View.HARDWARE]) {
      await page.goto(`${url}/#/?view=${view}`);
      const head = page.locator('.workspace-head');
      const create = head.getByRole('button', { name: '+ Create resource', exact: true });
      await expect(create).toBeVisible();
      const edge = page.getByRole('separator', { name: 'Width of the navigation', exact: true });
      await edge.focus();
      for (let width = Number(await edge.getAttribute('aria-valuenow')); ;) {
        const boxes = await head.evaluate((element) => {
          const range = document.createRange();
          range.selectNodeContents(element.querySelector('h1')!);
          return [range, ...element.querySelectorAll('button')].map((part) => {
            const { left, right, top, bottom } = part.getBoundingClientRect();
            return { left, right, top, bottom };
          });
        });
        for (const [index, a] of boxes.entries()) {
          expect(a.right).toBeLessThanOrEqual(1280);
          for (const b of boxes.slice(index + 1))
            expect(
              a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top,
              `parts overlap beside a tree of ${width}px`,
            ).toBe(true);
        }
        await page.keyboard.press('ArrowRight');
        const next = Number(await edge.getAttribute('aria-valuenow'));
        if (next === width) break;
        width = next;
      }
      await head.getByRole('button', { name: 'More', exact: true }).click();
      await expect(page.getByRole('button', { name: 'Import CSV', exact: true })).toBeVisible();
    }
  });
});

test('a replaced card leaves the tree together with its open ports', async ({ page }) => {
  // The new card repeats the labels of the old one, and must not pass for it.
  await withFieldHost(async (url) => {
    const f = await denseChassis(url, 1, 2);
    await page.setViewportSize(DESKTOP);
    await page.goto(`${url}/#/?view=${f.m.View.HARDWARE}`);
    for (const name of ['R07', 'Core chassis', 'Slot 1', 'LC-01']) await expandRow(page, name);
    await expect(treeRow(page, '01')).toBeVisible();

    const next = await f.card('LC-01');
    await f.install(f.slots[0], next.part, f.cards[0].part);
    await expect(treeRow(page, '01')).toHaveCount(0);
    // The removed card has no place now, and the new one is in the slot; neither is open.
    const cards = treeRow(page, 'LC-01');
    await expect(cards).toHaveCount(2);
    for (const card of await cards.all())
      await expect(card).toHaveAttribute('aria-expanded', 'false');
    await expect(treeRow(page, 'Slot 1')).toHaveAttribute('aria-expanded', 'true');
  });
});

test('the keyboard opens, closes and leaves branches', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const site = await create(m.AssetKind.SITE, 'Main site');
    const rack = await create(m.AssetKind.RACK, 'R07', site);
    await create(m.AssetKind.DEVICE, 'Server', rack);
    await create(m.AssetKind.SITE, 'Second site');
    await page.setViewportSize(DESKTOP);
    await page.goto(url);
    const tree = resourceTree(page);
    const active = tree.locator('.resource-row.active');
    await (await openFind(page)).focus();
    await page.keyboard.press('ArrowDown');
    await expect(tree).toBeFocused();
    await expect(active).toHaveAccessibleName(/^Main site,/);
    await page.keyboard.press('ArrowRight');
    await expect(treeRow(page, 'Main site')).toHaveAttribute('aria-expanded', 'true');
    await expect(treeRow(page, 'R07')).toBeVisible();
    await page.keyboard.press('ArrowRight');
    await expect(active).toHaveAccessibleName(/^R07,/);
    await expect(tree).toHaveAttribute('aria-activedescendant', (await active.getAttribute('id'))!);
    await page.keyboard.press('End');
    await expect(active).toHaveAccessibleName(/^Second site,/);
    await page.keyboard.press('ArrowUp');
    await page.keyboard.press('ArrowLeft');
    await expect(active).toHaveAccessibleName(/^Main site,/);
    await page.keyboard.press('ArrowLeft');
    await expect(treeRow(page, 'R07')).toHaveCount(0);
    await page.keyboard.press('Enter');
    await expect(currentPlace(page).locator('[aria-current]')).toHaveText('Main site');
    await expect(tree).toBeFocused();
  });
});

test('Enter opens the marked row on the screen, wherever the keyboard went', async ({ page }) => {
  // The level continues past what is read, and the row that is not read yet takes no mark.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    for (const name of ['R07', 'R08']) await create(m.AssetKind.RACK, name);
    for (let i = 1; i <= 55; i++)
      await create(m.AssetKind.DEVICE, `spine-${String(i).padStart(2, '0')}`);
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(url);
    await expect(treeRow(page, 'spine-01')).toBeVisible();
    const tree = resourceTree(page);
    const active = tree.locator('.resource-row.active');
    const here = currentPlace(page).locator('[aria-current]');
    // The height of the tree is not whole, so less than a pixel of a row at its edge is cut.
    const whole = { ratio: 31 / 32 };
    /** The mark is on the screen, and Enter opens the resource that has it. */
    const expectEnterOpensMarked = async () => {
      await expect(active).toBeInViewport(whole);
      const name = (await active.getAttribute('title'))!;
      await page.keyboard.press('Enter');
      await expect(
        details(page).getByRole('heading', { name, exact: true }).or(here.getByText(name)),
      ).not.toHaveCount(0);
      await page.goBack();
      await expect(details(page)).toHaveCount(0);
      await expect(tree).toBeFocused();
      await expect(active).toHaveAttribute('title', name);
      await expect(active).toBeInViewport(whole);
    };
    await (await openFind(page)).focus();
    for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowDown');
    await expect(active).toHaveAttribute('title', 'spine-01');
    await page.keyboard.press('End');
    await expect(active).not.toHaveAttribute('title', 'spine-01');
    await expectEnterOpensMarked();

    // Each End goes on from what has been read meanwhile, up to the last page.
    await expect(async () => {
      await page.keyboard.press('End');
      await expect(active).toBeInViewport({ ...whole, timeout: 100 });
      await expect(active).toHaveAttribute('title', 'spine-55', { timeout: 100 });
    }).toPass({ intervals: [10] });
    await expectEnterOpensMarked();

    await page.keyboard.press('PageUp');
    await expect(active).not.toHaveAttribute('title', 'spine-55');
    await expectEnterOpensMarked();
    await page.keyboard.press('Home');
    await expect(active).toHaveAttribute('title', 'R07');
    await expect(active).toBeInViewport({ ratio: 1 });

    // The wheel leaves the marked row behind: Enter brings it back before it opens anything.
    // It scrolls smoothly, and what is left of it after Enter would take the row away again.
    const wheeled = await tree.evaluateHandle((element) => ({
      scroll: new Promise<void>((done) =>
        element.addEventListener('scrollend', () => element.scrollTop >= 900 && done()),
      ),
    }));
    await tree.hover();
    await page.mouse.wheel(0, 900);
    await wheeled.evaluate(({ scroll }) => scroll);
    await expect(active).not.toBeInViewport();
    const address = page.url();
    await page.keyboard.press('Enter');
    await expect(active).toHaveAttribute('title', 'R07');
    await expect(active).toBeInViewport({ ratio: 1 });
    expect(page.url()).toBe(address);
    await page.keyboard.press('Enter');
    await expect(here).toHaveText('R07');
  });
});

test('the keyboard returns to the row it marked, and a held key opens nothing', async ({
  page,
}) => {
  // Scrolling far takes the marked row out of the document; the tree must not name a row that
  // is not there, nor open one that the person has not seen marked.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    for (let i = 1; i <= 75; i++)
      await create(m.AssetKind.DEVICE, `spine-${String(i).padStart(2, '0')}`);
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(url);
    await expect(treeRow(page, 'spine-01')).toBeVisible();
    const tree = resourceTree(page);
    const active = tree.locator('.resource-row.active');
    const whole = { ratio: 31 / 32 };
    const expectNamed = async () =>
      expect(tree).toHaveAttribute('aria-activedescendant', (await active.getAttribute('id'))!);
    /** Whatever an event has set off is done and drawn. */
    const nextFrame = () =>
      page.evaluate(
        () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))),
      );
    const leaveBehind = async () => {
      await tree.hover();
      await page.mouse.wheel(0, -10_000);
      await expect(treeRow(page, 'spine-01')).toBeInViewport(whole);
      await expect(active).toHaveCount(0);
      await expect(tree).not.toHaveAttribute('aria-activedescendant');
    };
    await tree.focus();
    await walkTo(page, 'spine-50');
    await expectNamed();

    // Free scrolling is not pulled back, not even when the window is left and entered again.
    await leaveBehind();
    // Virtualizing away the marked row must leave a visible keyboard focus indicator.
    await expect(tree).toBeFocused();
    await expect(tree).toHaveCSS('outline-style', 'solid', { timeout: 5000 });
    await expect(tree).toHaveCSS('outline-width', '2px');
    await expect(tree).toHaveCSS('outline-offset', '-2px');
    await tree.evaluate((element) => {
      element.dispatchEvent(new FocusEvent('blur'));
      element.dispatchEvent(new FocusEvent('focus'));
    });
    await nextFrame();
    await expect(treeRow(page, 'spine-01')).toBeInViewport(whole);

    // The row that comes back by scrolling is named again.
    await page.mouse.wheel(0, 49 * 32);
    await expect(active).toHaveAttribute('title', 'spine-50');
    await expectNamed();

    // Coming back with the keyboard shows the row at once.
    await leaveBehind();
    await page.keyboard.press('Tab');
    await expect(page.getByRole('separator')).toBeFocused();
    await page.keyboard.press('Shift+Tab');
    await expect(tree).toBeFocused();
    await expect(active).toHaveAttribute('title', 'spine-50');
    await expect(active).toBeInViewport(whole);
    await expectNamed();

    // One press of Enter or Space, however long, only brings the row back.
    const address = page.url();
    for (const key of ['Enter', 'Space']) {
      await leaveBehind();
      await page.keyboard.down(key);
      await expect(active).toBeInViewport(whole);
      await page.keyboard.down(key);
      await page.keyboard.up(key);
      await nextFrame();
      expect(page.url()).toBe(address);
      await expect(details(page)).toHaveCount(0);
    }
    await page.keyboard.press('Enter');
    await expect(
      details(page).getByRole('heading', { name: 'spine-50', exact: true }),
    ).toBeVisible();
  });
});

test('the keyboard waits for a page that has not arrived without losing its row', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    await create(m.AssetKind.DEVICE, 'edge-07', rack);
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(url);
    await expect(treeRow(page, 'R07')).toBeVisible();
    const held = await holdReads(page, 'browse', rack);
    await expandRow(page, 'R07');
    await held.arrived;
    const active = resourceTree(page).locator('.resource-row.active');
    await resourceTree(page).focus();
    for (const key of ['End', 'PageDown', 'ArrowDown']) {
      await page.keyboard.press(key);
      await expect(active).toHaveAttribute('title', 'R07');
      await expect(active).toBeInViewport({ ratio: 1 });
    }
    held.release();
    await expect(treeRow(page, 'edge-07')).toBeVisible();
    await page.keyboard.press('End');
    await expect(active).toHaveAttribute('title', 'edge-07');
  });
});

test('the search of the tree leaves the list alone and returns to the open branches', async ({
  page,
}) => {
  // A device that is placed nowhere has no branch to look into.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const site = await create(m.AssetKind.SITE, 'Main site');
    const rack = await create(m.AssetKind.RACK, 'R07', site);
    await create(m.AssetKind.DEVICE, 'edge-07', rack);
    await create(m.AssetKind.DEVICE, 'edge-08');
    await page.setViewportSize(DESKTOP);
    await page.goto(`${url}/#/?search=site`);
    await expect(rowsOf(page)).toHaveCount(1);
    await expandRow(page, 'Main site');
    const address = page.url();

    await (await openFind(page)).fill('edge');
    await expect(matches(page).getByRole('treeitem')).toHaveCount(2);
    await expect(treeRow(page, 'edge-07', matches(page))).toContainText('Main site / R07');
    await expect(treeRow(page, 'edge-08', matches(page))).toContainText('Place not known');
    expect(page.url()).toBe(address);
    await expect(rowsOf(page)).toHaveCount(1);
    await expect(page.getByLabel('Search inventory', { exact: true })).toHaveValue('site');

    await (await openFind(page)).fill('');
    await expect(treeRow(page, 'R07')).toBeVisible();
    await expect(treeRow(page, 'edge-07')).toHaveCount(0);

    await (await openFind(page)).fill('edge-07');
    await treeRow(page, 'edge-07', matches(page)).click();
    await expect(currentPlace(page).locator('[aria-current]')).toHaveText('edge-07');
    await (await openFind(page)).fill('');
    await expect(treeRow(page, 'edge-07')).toHaveAttribute('aria-current', 'true');
  });
});

test('a wide level names no total and tells equal names apart across its pages', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    for (let i = 0; i < 24; i++)
      await create(m.AssetKind.DEVICE, `a-${String(i).padStart(2, '0')}`, rack);
    // The first of them ends one page and the second starts the next.
    for (const description of ['Left feed', 'Right feed'])
      await rpc(
        {
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.DEVICE,
            parent: rack,
            changes: [textField('name', 'edge-07'), textField('description', description)],
          }),
        },
        rack,
      );
    for (let i = 0; i < 60; i++)
      await create(m.AssetKind.DEVICE, `z-${String(i).padStart(2, '0')}`, rack);
    await page.setViewportSize({ width: 1440, height: 600 });
    await page.goto(url);
    await expandRow(page, 'R07');
    await expect(treeRow(page, 'a-00')).toHaveAttribute('aria-setsize', '-1');
    await expect(treeRow(page, 'a-00')).toHaveAttribute('aria-posinset', '1');
    // The wheel leaves the keyboard mark on the rack. Clearing a search must
    // restore the visible devices, even when the marked rack is off screen.
    const tree = resourceTree(page);
    await tree.hover();
    await page.mouse.wheel(0, 15 * 32);
    await expect(treeRow(page, 'a-16')).toBeInViewport({ ratio: 1 });
    await expect(treeRow(page, 'R07')).not.toBeInViewport();
    // Let the wheel finish before recording the position to return to.
    const position = 15 * 32;
    await expect.poll(() => tree.evaluate((element) => element.scrollTop)).toBe(position);
    await (await openFind(page)).fill('z-55');
    await expect(treeRow(page, 'z-55', matches(page))).toBeVisible();
    await page.getByRole('button', { name: 'Clear', exact: true }).click();
    await expect(tree).toBeVisible();
    await expect
      .poll(() => tree.evaluate((element) => element.scrollTop), { timeout: 5000 })
      .toBe(position);
    await expect(treeRow(page, 'a-16')).toBeInViewport({ ratio: 1 });
    await resourceTree(page).focus();
    await walkTo(page, 'edge-07');
    const twins = treeRow(page, 'edge-07');
    await expect(twins).toHaveCount(2);
    await expect(twins.first()).toContainText('Left feed');
    await expect(twins.last()).toContainText('Right feed');
    await walkTo(page, 'z-59');
    await expect(treeRow(page, 'z-59')).toHaveAttribute('aria-setsize', '86');
    await page.keyboard.press('Home');
    await expect(treeRow(page, 'R07')).toBeVisible();
    await expect(treeRow(page, 'a-00')).toBeVisible();
  });
});

test('equal names are told apart around a name in other letters', async ({ page }) => {
  // The order ignores the case, so another spelling can stand between two equal names.
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const devices: AssetRef[] = [];
    for (let i = 0; i < 3; i++) devices.push(await create(m.AssetKind.DEVICE, 'EDGE', rack));
    // Rows of one name follow the order of their identities.
    devices.sort((a, b) => (a.assetId < b.assetId ? -1 : 1));
    for (const [at, [name, description]] of [
      ['EDGE', 'Left feed'],
      ['edge', 'Lab'],
      ['EDGE', 'Right feed'],
    ].entries())
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          target: devices[at],
          expected: 1n,
          kind: m.AssetKind.DEVICE,
          changes: [textField('name', name), textField('description', description)],
        }),
      });
    await page.setViewportSize(DESKTOP);
    await page.goto(url);
    await expandRow(page, 'R07');
    const rows = resourceTree(page).getByRole('treeitem', { name: /^edge/i });
    await expect(rows).toHaveText([/EDGE · Left feed$/, /edge$/, /EDGE · Right feed$/]);
  });
});

test('a branch closed during its read stays closed and a failed one can be read again', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const slow = await create(m.AssetKind.RACK, 'Slow rack');
    await create(m.AssetKind.DEVICE, 'Late server', slow);
    const other = await create(m.AssetKind.RACK, 'Other rack');
    await create(m.AssetKind.DEVICE, 'Other server', other);
    await page.setViewportSize(DESKTOP);
    await page.goto(url);
    const held = await holdReads(page, 'browse', slow);
    await expandRow(page, 'Slow rack');
    await held.arrived;
    // Another branch does not wait for the first one.
    await expandRow(page, 'Other rack');
    await expect(treeRow(page, 'Other server')).toBeVisible();
    await treeRow(page, 'Slow rack').getByRole('button').click();
    held.release();
    await expect(treeRow(page, 'Slow rack')).toHaveAttribute('aria-expanded', 'false');
    await expect(treeRow(page, 'Late server')).toHaveCount(0);

    await page.unroute(CALLS);
    let failing = true;
    await page.route(CALLS, (route) => {
      const { command } = sentRequest(route);
      return failing && command.oneofKind === 'browse' ? route.abort('failed') : route.continue();
    });
    await expandRow(page, 'Slow rack');
    const again = resourceTree(page).getByRole('button', { name: /^Retry/ });
    await expect(again).toBeVisible();
    await expect(treeRow(page, 'Other server')).toBeVisible();
    failing = false;
    await again.click();
    await expect(treeRow(page, 'Late server')).toBeVisible();
  });
});

test('a failed branch is read again from the keyboard, which stays at its row', async ({
  page,
}) => {
  // The button goes away once the contents arrive and must not take the focus with it.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    for (const name of ['R07', 'R08']) {
      const rack = await create(m.AssetKind.RACK, name);
      await create(m.AssetKind.DEVICE, 'edge-07', rack);
    }
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(url);
    await expandRow(page, 'R07');
    await expect(treeRow(page, 'edge-07')).toHaveCount(1);
    const tree = resourceTree(page);
    const active = tree.locator('.resource-row.active');
    const failed = tree.locator('.resource-row', { has: page.getByRole('alert') });
    const again = failed.getByRole('button');
    let answer: 'fail' | Promise<void> = 'fail';
    await page.route(CALLS, async (route) => {
      if (sentRequest(route).command.oneofKind !== 'browse') return route.continue();
      if (answer === 'fail') return route.abort('failed');
      await answer;
      return route.continue();
    });

    await (await openFind(page)).focus();
    await page.keyboard.press('Tab');
    await page.keyboard.press('End');
    await expect(active).toHaveAttribute('title', 'R08');
    await page.keyboard.press('ArrowRight');
    await expect(again).toBeVisible();
    await expect(failed.getByRole('alert')).toHaveText('Couldn’t load contents');
    await expect(again).toHaveText('Retry');
    await expect(again).toHaveAccessibleName('Retry loading R08');
    const lines = await again.evaluate((button) => {
      const range = document.createRange();
      range.selectNodeContents(button.querySelector('.q-btn__content .block')!);
      return new Set([...range.getClientRects()].map(({ top }) => top)).size;
    });
    expect(lines).toBe(1);

    await page.keyboard.press('Tab');
    await expect(again).toBeFocused();
    answer = Promise.resolve();
    await page.keyboard.press('Enter');
    await expect(treeRow(page, 'edge-07')).toHaveCount(2);
    await expect(tree).toBeFocused();
    await expect(active).toHaveAttribute('title', 'R08');
    await page.keyboard.press('ArrowRight');
    await expect(active).toHaveAttribute('title', 'edge-07');
    await page.keyboard.press('ArrowLeft');
    await expect(active).toHaveAttribute('title', 'R08');

    // A person who goes elsewhere during the read stays there.
    await page.keyboard.press('ArrowLeft');
    await expect(treeRow(page, 'edge-07')).toHaveCount(1);
    answer = 'fail';
    await page.keyboard.press('ArrowRight');
    await expect(again).toBeVisible();
    const held = Promise.withResolvers<void>();
    answer = held.promise;
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await (await openFind(page)).focus();
    held.resolve();
    await expect(treeRow(page, 'edge-07')).toHaveCount(2);
    await expect(findField(page)).toBeFocused();
  });
});

for (const way of ['Enter', 'a click'])
  test(`Retry for the whole tree by ${way} stays at the rows on the screen`, async ({ page }) => {
    // The wheel leaves the active row far above, and Retry must not go back to it.
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const rack = await create(m.AssetKind.RACK, 'R07');
      for (let i = 0; i < 60; i++)
        await create(m.AssetKind.DEVICE, `a-${String(i).padStart(2, '0')}`, rack);
      await page.setViewportSize({ width: 1280, height: 720 });
      await page.goto(url);
      await expandRow(page, 'R07');
      const tree = resourceTree(page);
      const active = tree.locator('.resource-row.active');
      const again = page.getByRole('button', { name: 'Retry loading resources', exact: true });
      const position = 30 * 32 + 16;
      const positionNow = () => tree.evaluate((element) => element.scrollTop);
      await tree.hover();
      await expect
        .poll(async () => {
          await page.mouse.wheel(0, position - (await positionNow()));
          return positionNow();
        })
        .toBe(position);
      await expect(treeRow(page, 'a-30')).toBeInViewport({ ratio: 1 });

      const breakAndRetry = async (change: string) => {
        await page.route(CALLS, (route) =>
          sentRequest(route).command.oneofKind === 'browse'
            ? route.fulfill({ status: 500 })
            : route.continue(),
        );
        await create(m.AssetKind.RACK, change);
        await expect(again).toBeVisible();
        await page.unroute(CALLS);
        if (way === 'Enter') await again.press('Enter');
        else await again.click();
        await expect(again).toHaveCount(0);
        await expect(tree).toBeFocused();
        expect(await positionNow()).toBe(position);
      };
      await breakAndRetry('Z1');
      await expect(active).toHaveAttribute('title', 'a-30');
      await expect(active).toBeInViewport({ ratio: 1 });
      // An active row in sight keeps the focus.
      await page.keyboard.press('ArrowDown');
      await expect(active).toHaveAttribute('title', 'a-31');
      await breakAndRetry('Z2');
      await expect(active).toHaveAttribute('title', 'a-31');
    });
  });

test('the wheel at the end of the tree does not move the page', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    for (let i = 0; i < 20; i++)
      await create(m.AssetKind.DEVICE, `a-${String(i).padStart(2, '0')}`, rack);
    await page.setViewportSize({ width: 1280, height: 500 });
    await page.goto(url);
    await expandRow(page, 'R07');
    await expect(treeRow(page, 'a-00')).toBeVisible();
    const tree = resourceTree(page);
    const place = () =>
      page.evaluate(() => {
        const { scrollTop, scrollHeight, clientHeight } = document.scrollingElement!;
        return { scrollTop, movable: scrollHeight > clientHeight };
      });
    expect(await place()).toEqual({ scrollTop: 0, movable: true });
    const left = () =>
      tree.evaluate(({ scrollHeight, scrollTop, clientHeight }) =>
        Math.round(scrollHeight - scrollTop - clientHeight),
      );
    await tree.hover();
    await expect
      .poll(async () => {
        await page.mouse.wheel(0, 2000);
        return left();
      })
      .toBe(0);
    await page.mouse.wheel(0, 2000);
    // Once the tree has moved back, the browser is done with the wheel turned before.
    await expect
      .poll(async () => {
        await page.mouse.wheel(0, -64);
        return left();
      })
      .toBeGreaterThan(0);
    expect(await place()).toEqual({ scrollTop: 0, movable: true });
  });
});

// Right leads into an open branch. Past contents that could not be read it would go on to the
// neighbor, as if that belonged to the branch.
test('Right on an open branch without readable contents stays at the branch', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    for (const name of ['R07', 'R08'])
      await create(m.AssetKind.DEVICE, 'edge-07', await create(m.AssetKind.RACK, name));
    await page.setViewportSize(DESKTOP);
    await page.goto(url);
    await expect(treeRow(page, 'R08')).toBeVisible();
    let failing = true;
    await page.route(CALLS, (route) =>
      failing && sentRequest(route).command.oneofKind === 'browse'
        ? route.abort('failed')
        : route.continue(),
    );
    const active = resourceTree(page).locator('.resource-row.active');
    await (await openFind(page)).focus();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Home');
    await expect(active).toHaveAttribute('title', 'R07');
    await page.keyboard.press('ArrowRight');
    const again = resourceTree(page).getByRole('button', { name: 'Retry loading R07' });
    await expect(again).toBeVisible();
    await page.keyboard.press('ArrowRight');
    await expect(active).toHaveAttribute('title', 'R07');
    // Down still goes on past it.
    await page.keyboard.press('ArrowDown');
    await expect(active).toHaveAttribute('title', 'R08');

    failing = false;
    await again.click();
    await expect(treeRow(page, 'edge-07')).toBeVisible();
    await expect(active).toHaveAttribute('title', 'R07');
    await page.keyboard.press('ArrowRight');
    await expect(active).toHaveAttribute('title', 'edge-07');
  });
});

for (const step of ['its own card', 'a card from its list'])
  test(`Back through ${step} returns to the branch chosen in the tree`, async ({ page }) => {
    // Both racks hold a device of the same name, so the name alone would lead to the other one.
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      for (const name of ['R07', 'R08']) {
        const rack = await create(m.AssetKind.RACK, name);
        const device = await create(m.AssetKind.DEVICE, 'edge-07', rack);
        await create(m.AssetKind.PORT, 'Gi1/0/24', device);
      }
      await page.setViewportSize({ width: 1280, height: 720 });
      await page.goto(url);
      for (const name of ['R07', 'R08']) await expandRow(page, name);
      await expect(treeRow(page, 'edge-07')).toHaveCount(2);
      const tree = resourceTree(page);
      const active = tree.locator('.resource-row.active');
      const here = currentPlace(page).locator('[aria-current]');
      await (await openFind(page)).focus();
      await page.keyboard.press('Tab');
      await page.keyboard.press('End');
      await page.keyboard.press('Enter');
      await expect(here).toHaveText('edge-07');

      const opener =
        step === 'its own card'
          ? page.getByRole('button', { name: 'Open card', exact: true })
          : rowsOf(page).getByRole('button', { name: 'Gi1/0/24', exact: true });
      await opener.focus();
      await page.keyboard.press('Enter');
      await expect(details(page)).toBeVisible();
      await page.goBack();
      await expect(details(page)).toHaveCount(0);
      // The way to its own card is drawn anew, so the name of the place stands for it.
      await expect(step === 'its own card' ? here : opener).toBeFocused();
      await page.goBack();
      await expect(here).toHaveText('All permitted infrastructure');
      await expect(tree).toBeFocused();
      await expect(active).toHaveAttribute('title', 'edge-07');
      await page.keyboard.press('ArrowUp');
      await expect(active).toHaveAttribute('title', 'R08');
    });
  });

for (const size of [{ width: 1280, height: 720 }, PHONE])
  // Only a phone, where the card covers the list, has the first of them.
  for (const way of [...(size === PHONE ? ['Back to inventory'] : []), 'Close resource details'])
    test(`"${way}" leaves no closed card behind at ${size.width}px`, async ({ page }) => {
      // Leaving the card is a step back, so the next one leads out of the device.
      await withFieldHost(async (url) => {
        const { m, create } = workspaceClient(url);
        const rack = await create(m.AssetKind.RACK, 'R08');
        const device = await create(m.AssetKind.DEVICE, 'edge-07', rack);
        const port = await create(m.AssetKind.PORT, 'Gi1/0/24', device);
        await page.setViewportSize(size);
        await page.goto(url);
        await expect(rowsOf(page)).toContainText('R08');
        const start = page.url();
        if (size === PHONE) await treeEntry(page).click();
        await expandRow(page, 'R08');
        await treeRow(page, 'edge-07').click();
        const opener = rowsOf(page).getByRole('button', { name: 'Gi1/0/24', exact: true });
        await opener.click();
        await expect(details(page)).toBeVisible();
        const card = page.url();
        await page.getByRole('button', { name: way, exact: true }).click();
        await expect(details(page)).toHaveCount(0);
        await expect(opener).toBeFocused();
        await page.goBack();
        await expect(rowsOf(page)).toContainText('R08');
        await expect(details(page)).toHaveCount(0);
        expect(page.url()).toBe(start);

        // A card opened by its address has no list behind it, and closing it stays here.
        await page.goto('about:blank');
        await page.goto(`${url}/#/?asset=${port.assetId}&incarnation=${port.incarnation}`);
        await expect(details(page)).toBeVisible();
        await page.getByRole('button', { name: way, exact: true }).click();
        await expect(details(page)).toHaveCount(0);
        await expect(rowsOf(page)).toContainText('R08');
        expect(page.url()).not.toBe(card);

        // Nothing here remembers what opened the card, but the row of it is on the screen.
        await page.goto('about:blank');
        await page.goto(card);
        await expect(details(page)).toBeVisible();
        const leave = page.getByRole('button', { name: way, exact: true });
        await leave.focus();
        await page.keyboard.press('Enter');
        await expect(details(page)).toHaveCount(0);
        await expect(opener).toBeFocused();

        // A list without that row is entered at the name of its place.
        await page.goto('about:blank');
        await page.goto(
          `${url}/#/?search=R08&asset=${port.assetId}&incarnation=${port.incarnation}`,
        );
        await expect(details(page)).toBeVisible();
        await leave.focus();
        await page.keyboard.press('Enter');
        await expect(details(page)).toHaveCount(0);
        await expect(rowsOf(page)).toHaveCount(1);
        await expect(currentPlace(page).locator('[aria-current]')).toBeFocused();
      });
    });

/** What the focus frames in the tree: the tree itself, its rows by title, or nothing. */
const framedIn = (page: Page) =>
  resourceTree(page).evaluate((tree) => {
    const framed = (element: Element) => getComputedStyle(element).outlineStyle !== 'none';
    const rows = [...tree.querySelectorAll('.resource-row')].filter(framed);
    return [...(framed(tree) ? ['tree'] : []), ...rows.map((row) => row.getAttribute('title'))];
  });

// A script gives the tree its focus after a click, which a browser takes for the keyboard. The
// pointer needs no frame, not even for the moment before a card takes the focus over.
test('a pointer draws no frames in the tree and the next key marks one row', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    for (const name of ['edge-07', 'edge-08']) await create(m.AssetKind.DEVICE, name, rack);
    for (let i = 1; i <= 40; i++)
      await create(m.AssetKind.DEVICE, `spine-${String(i).padStart(2, '0')}`);
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(url);
    await expect(treeRow(page, 'R07')).toBeVisible();
    const tree = resourceTree(page);
    // Every drawn frame counts: a flash is over before an assertion could look.
    await tree.evaluate((element) => {
      const seen: string[] = [];
      Object.assign(window, { seen });
      const look = () => {
        const framed = [element, ...element.querySelectorAll('.resource-row')].filter(
          (it) => getComputedStyle(it).outlineStyle !== 'none',
        );
        if (framed.length) seen.push(framed.map((it) => it.getAttribute('title')).join());
        if (element.scrollTop) seen.push(`scrolled to ${element.scrollTop}`);
        requestAnimationFrame(look);
      };
      look();
    });
    const seen = () => page.evaluate(() => (window as unknown as { seen: string[] }).seen);
    /** Presses what is on the screen now; a locator would scroll to it first. */
    const press = async (name: string, part: 'name' | 'arrow') => {
      const row = treeRow(page, name);
      const target = part === 'arrow' ? row.getByRole('button') : row.getByText(name);
      const before = (await row.boundingBox())!;
      const { x, y, width, height } = (await target.boundingBox())!;
      await page.mouse.click(x + width / 2, y + height / 2);
      return async () => expect((await row.boundingBox())!.y).toBe(before.y);
    };
    const enter = async (name: string) => {
      const stays = await press(name, 'name');
      await expect(placeName(page)).toHaveText(name);
      await expect(details(page)).toHaveCount(0);
      await expect(treeRow(page, name)).toHaveAttribute('aria-current', 'true');
      await expect(tree).toBeFocused();
      await stays();
    };
    const inspect = async (name: string) => {
      const stays = await press(name, 'name');
      await expect(details(page).getByRole('heading', { name, exact: true })).toBeFocused();
      await stays();
    };
    const arrowStays = await press('R07', 'arrow');
    await expect(treeRow(page, 'edge-07')).toBeVisible();
    await arrowStays();
    await enter('R07');
    await enter('R07');
    await inspect('edge-07');
    await inspect('edge-08');
    // The open card has room to scroll the page beside the tree.
    await page.mouse.move(900, 500);
    await page.mouse.wheel(0, 200);
    await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(0);
    await enter('R07');
    expect(await seen()).toEqual([]);

    // The keyboard goes on from the chosen row and says at once where it is.
    await page.keyboard.press('ArrowDown');
    await expect.poll(() => framedIn(page)).toEqual(['edge-07']);
    await enter('R07');
    await expect.poll(() => framedIn(page)).toEqual([]);

    // The arrow of a branch leaves the keyboard in the tree as its name does.
    await press('R07', 'arrow');
    await expect(treeRow(page, 'edge-07')).toHaveCount(0);
    await expect(tree).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect.poll(() => framedIn(page)).toEqual(['spine-01']);

    // Only a marked row that is out of sight leaves the frame to the whole tree.
    await tree.hover();
    await page.mouse.wheel(0, 500);
    await expect(treeRow(page, 'spine-01')).not.toBeInViewport();
    await expect.poll(() => framedIn(page)).toContain('tree');
    // A headless browser can undo a turn of the wheel that closely follows the opposite one.
    await expect(async () => {
      await page.mouse.wheel(0, -500);
      await expect.poll(() => framedIn(page), { timeout: 1_000 }).toEqual(['spine-01']);
    }).toPass();
  });
});

for (const touch of [false, true])
  test.describe(touch ? 'by touch' : 'by mouse', () => {
    test.use({ hasTouch: touch });
    // Opening a card and going Back move the focus by a script, which a browser takes for the
    // keyboard. A name is no field, so it never has a frame, only a small mark for the keyboard.
    test('a card and Back show the focus to the keyboard alone', async ({ page }) => {
      await withFieldHost(async (url) => {
        const { m, create } = workspaceClient(url);
        for (const name of ['host-01', 'host-02']) await create(m.AssetKind.DEVICE, name);
        await page.setViewportSize({ width: 1280, height: 720 });
        await page.goto(url);
        await expect(treeRow(page, 'host-01')).toBeVisible();
        // Every drawn frame counts: a flash is over before an assertion could look.
        await page.evaluate(() => {
          const seen: string[] = [];
          Object.assign(window, { seen });
          const look = () => {
            const focus = document.activeElement!;
            const row = document.querySelector('[role=tree]:focus .resource-row.active');
            const name = focus.tagName === 'H2' ? focus : undefined;
            for (const [what, element] of Object.entries({ focus, row, name }))
              if (element && getComputedStyle(element).outlineStyle !== 'none')
                seen.push(`frame of ${what}`);
            if (name && getComputedStyle(name, '::before').content !== 'none')
              seen.push(`mark at ${name.textContent.trim()}`);
            requestAnimationFrame(look);
          };
          look();
        });
        /** What has shown the focus since the last call, up to what is drawn now. */
        const shown = () =>
          page.evaluate(
            () =>
              new Promise<string[]>((done) =>
                requestAnimationFrame(() =>
                  requestAnimationFrame(() => {
                    const { seen } = window as unknown as { seen: string[] };
                    done([...new Set(seen.splice(0))]);
                  }),
                ),
              ),
          );
        const heading = (name: string) =>
          details(page).getByRole('heading', { name, exact: true, level: 2 });
        const inTree = (name: string) => treeRow(page, name).getByText(name);
        const inTable = (name: string) => rowsOf(page).getByRole('button', { name, exact: true });
        const press = (target: ReturnType<typeof inTree>) =>
          touch ? target.tap() : target.click();

        await press(inTree('host-01'));
        await expect(heading('host-01')).toBeFocused();
        await press(inTree('host-02'));
        await expect(heading('host-02')).toBeFocused();
        /** Back through both cards leads to the very row that opened the first of them. */
        const backToFirst = async () => {
          await page.goBack();
          await expect(heading('host-01')).toBeFocused();
          await expect(treeRow(page, 'host-01')).toHaveAttribute('aria-current', 'true');
          await expect(treeRow(page, 'host-02')).not.toHaveAttribute('aria-current');
          await page.goBack();
          await expect(details(page)).toHaveCount(0);
          await expect(resourceTree(page)).toBeFocused();
          await expect(resourceTree(page)).toHaveAttribute(
            'aria-activedescendant',
            (await treeRow(page, 'host-01').getAttribute('id'))!,
          );
        };
        await backToFirst();
        await press(inTable('host-02'));
        await expect(heading('host-02')).toBeFocused();
        await page.goBack();
        await expect(inTable('host-02')).toBeFocused();
        await press(inTable('host-02'));
        await expect(heading('host-02')).toBeFocused();
        expect(await shown()).toEqual([]);

        // The next Tab goes on from the name to a control of the card, which shows its focus.
        await page.keyboard.press('Tab');
        await expect(details(page).locator(':focus')).toHaveCSS('outline-style', 'solid');
        await page.goBack();
        await expect(inTable('host-02')).toBeFocused();
        await expect(inTable('host-02')).toHaveCSS('outline-style', 'solid');
        await shown();

        // The same card opened with the keyboard marks its name, from either list.
        await page.keyboard.press('Enter');
        await expect(heading('host-02')).toBeFocused();
        const fromTable = await shown();
        expect(fromTable).toContain('mark at host-02');
        expect(fromTable).not.toContain('frame of name');
        /** Enters the tree as a person does, from the field above it, and marks one of its ends. */
        const walk = async (key: 'Home' | 'End', name: string) => {
          await (await openFind(page)).click();
          await page.keyboard.press('Tab');
          await expect(resourceTree(page)).toBeFocused();
          await page.keyboard.press(key);
          await expect.poll(() => framedIn(page)).toEqual([name]);
        };
        await walk('Home', 'host-01');
        await page.keyboard.press('Enter');
        await expect(heading('host-01')).toBeFocused();
        const fromTree = await shown();
        expect(fromTree).toContain('mark at host-01');
        expect(fromTree).not.toContain('frame of name');
        await page.goBack();
        await expect(heading('host-02')).toBeFocused();
        await page.goBack();
        await expect(inTable('host-02')).toBeFocused();
        await expect(inTable('host-02')).toHaveCSS('outline-style', 'solid');

        // A row of the tree chosen with the keyboard is framed again after Back.
        await walk('End', 'host-02');
        await page.keyboard.press('Enter');
        await expect(heading('host-02')).toBeFocused();
        await page.goBack();
        await expect(resourceTree(page)).toBeFocused();
        await expect.poll(() => framedIn(page)).toEqual(['host-02']);
        // A pointer after the keyboard shows nothing, and the first key after its Back does.
        await press(inTree('host-01'));
        await expect(heading('host-01')).toBeFocused();
        await shown();
        await page.goBack();
        await expect(resourceTree(page)).toBeFocused();
        expect(await shown()).toEqual([]);
        await page.keyboard.press('ArrowDown');
        await expect.poll(() => framedIn(page)).toEqual(['host-02']);
        // Enter after Back through two cards opens the row named there, not the last one chosen.
        await press(inTree('host-01'));
        await expect(heading('host-01')).toBeFocused();
        await press(inTree('host-02'));
        await expect(heading('host-02')).toBeFocused();
        await backToFirst();
        await page.keyboard.press('Enter');
        await expect(heading('host-01')).toBeFocused();
      });
    });
  });

test('Back after a click marks the row that the keyboard goes on from', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    await create(m.AssetKind.DEVICE, 'edge-07', rack);
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(url);
    await expect(treeRow(page, 'R07')).toBeVisible();
    await (await openFind(page)).focus();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await expect(placeName(page)).toHaveText('R07');
    // One of one is not in the plural.
    await expect(page.getByText('1 resource', { exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Open card', exact: true }).click();
    await expect(details(page)).toBeVisible();
    await page.goBack();
    await expect(details(page)).toHaveCount(0);
    await page.goBack();
    await expect(resourceTree(page)).toBeFocused();
    const active = resourceTree(page).locator('.resource-row.active');
    await expect(active).toHaveAttribute('title', 'R07');
    await expect(active).toHaveCSS('outline-style', 'solid');
    await expect(active).not.toHaveAttribute('aria-current');
  });
});

test('Back on a phone returns to the button of the tree in which a branch was chosen', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    await create(m.AssetKind.DEVICE, 'edge-07', await create(m.AssetKind.RACK, 'R07'));
    await page.setViewportSize(PHONE);
    await page.goto(url);
    const browse = treeEntry(page);
    const here = placeName(page);
    await browse.click();
    await treeRow(page, 'R07').click();
    await expect(here).toHaveText('R07');
    await expect(browse).toBeFocused();
    await page.getByRole('button', { name: 'Open card', exact: true }).click();
    await expect(details(page)).toBeVisible();
    await page.goBack();
    await expect(details(page)).toHaveCount(0);
    await page.goBack();
    await expect(here).toHaveText('All permitted infrastructure');
    await expect(browse).toBeFocused();
  });
});

// The row of the same leaf in the list is below the fold, where the next Enter would open a card
// that the person does not see.
test('Back from a leaf on a phone returns to the visible button of the tree', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    for (let at = 0; at < 24; at++)
      await create(m.AssetKind.DEVICE, `host-${String(at).padStart(2, '0')}`);
    await page.setViewportSize({ width: 375, height: 720 });
    await page.goto(url);
    const browse = treeEntry(page);
    const heading = (name: string) =>
      details(page).getByRole('heading', { name, exact: true, level: 2 });
    const choose = async (name: string) => {
      await browse.click();
      await treeRow(page, name).click();
      await expect(heading(name)).toBeFocused();
    };
    const close = async () => {
      await page.keyboard.press('Tab');
      await expect(details(page).locator(':focus')).toHaveAccessibleName('Close resource details');
      await page.keyboard.press('Enter');
    };
    const link = rowsOf(page).getByRole('button', { name: 'host-20', exact: true });
    await expect(link).toBeAttached();
    await expect(link).not.toBeInViewport();

    await choose('host-20');
    await close();
    await expect(details(page)).toHaveCount(0);
    await expect(browse).toBeFocused();
    await expect(browse).toBeInViewport({ ratio: 1 });

    // Two cards on, the tree still goes on from the row that opened the first of them.
    await choose('host-20');
    await choose('host-01');
    await close();
    await expect(heading('host-20')).toBeFocused();
    await close();
    await expect(details(page)).toHaveCount(0);
    await expect(browse).toBeFocused();
    await expect(browse).toBeInViewport({ ratio: 1 });
    await page.keyboard.press('Enter');
    await expect(resourceTree(page).locator('.resource-row.active')).toHaveAttribute(
      'title',
      'host-20',
    );
    await expect(treeRow(page, 'host-20')).toBeInViewport({ ratio: 1 });
    await page.getByRole('dialog').getByRole('button', { name: 'Back', exact: true }).click();

    // A card opened from the list still returns to its own row there.
    await link.click();
    await expect(heading('host-20')).toBeFocused();
    await close();
    await expect(link).toBeFocused();
    await expect(link).toBeInViewport({ ratio: 1 });
  });
});

// One address belongs to its prefix and stands at the top too, as in any shared placement.
test('one row of a shared resource is current, the one that was chosen', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const { L2_DOMAIN, ADDRESS_SPACE, PREFIX, IP_ADDRESS, DEVICE } = m.AssetKind;
    await create(L2_DOMAIN, 'Applications domain');
    const space = await create(ADDRESS_SPACE, 'Main space');
    const allocate = (kind: number, name: string, cidr: string) =>
      rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind,
          name,
          cidr,
          addressSpace: space,
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      });
    await allocate(PREFIX, 'Applications', '198.51.100.0/24');
    await allocate(IP_ADDRESS, 'Applications gateway', '198.51.100.1/24');
    await create(DEVICE, 'vm-api');
    await page.setViewportSize(DESKTOP);
    await page.goto(url);
    await expandRow(page, 'Applications');
    const rows = treeRow(page, 'Applications gateway');
    await expect(rows).toHaveCount(2);
    const inner = resourceTree(page).locator('[aria-level="2"][title^="Applications gateway"]');
    const outer = resourceTree(page).locator('[aria-level="1"][title^="Applications gateway"]');
    const current = resourceTree(page).locator('[aria-current]');
    const only = async (row: typeof inner) => {
      await expect(row).toHaveAttribute('aria-current', 'true');
      await expect(current).toHaveCount(1);
    };
    const heading = (name: string) =>
      details(page).getByRole('heading', { name, exact: true, level: 2 });

    await inner.click();
    await expect(heading('Applications gateway')).toBeFocused();
    await only(inner);
    // The same card is open already, so only the mark goes over to the other way.
    await outer.click();
    await only(outer);
    await inner.click();
    await only(inner);
    // The keyboard passes other rows, and the open one stays where it is.
    await resourceTree(page).focus();
    await page.keyboard.press('End');
    await expect(resourceTree(page).locator('.resource-row.active')).toHaveAttribute(
      'title',
      'vm-api',
    );
    await only(inner);

    await page.keyboard.press('Enter');
    await expect(heading('vm-api')).toBeFocused();
    await only(treeRow(page, 'vm-api'));
    await page.goBack();
    await expect(heading('Applications gateway')).toBeFocused();
    await only(inner);
    // A closed branch hides the current row and passes its mark to no other.
    await treeRow(page, 'Applications')
      .getByRole('button', { name: /^Collapse / })
      .click();
    await expect(current).toHaveCount(0);
    await expandRow(page, 'Applications');
    await only(inner);

    // The branch that was opened anew has other rows, and Back still ends on the one of this way.
    const active = resourceTree(page).locator('.resource-row.active');
    const leaveForHost = async () => {
      await treeRow(page, 'vm-api').click();
      await expect(heading('vm-api')).toBeFocused();
    };
    const backToTree = async () => {
      await page.goBack();
      await expect(heading('Applications gateway')).toBeFocused();
      await page.goBack();
      await expect(details(page)).toHaveCount(0);
      await expect(resourceTree(page)).toBeFocused();
    };
    await leaveForHost();
    await backToTree();
    await expect(active).toHaveAttribute('aria-level', '2');
    await page.keyboard.press('Enter');
    await expect(heading('Applications gateway')).toBeFocused();
    await only(inner);

    // A branch that was left closed stays closed, and its own row takes the place of the hidden one.
    await leaveForHost();
    await treeRow(page, 'Applications')
      .getByRole('button', { name: /^Collapse / })
      .click();
    await backToTree();
    await expect(active).toHaveAttribute('title', /^Applications(?! gateway| domain)/);
    await expect(active).toHaveAttribute('aria-expanded', 'false');

    // A resource with a single row is marked there, wherever it was opened from.
    await rowsOf(page).getByRole('button', { name: 'vm-api', exact: true }).click();
    await expect(heading('vm-api')).toBeFocused();
    await only(treeRow(page, 'vm-api'));
  });
});

// The field stays usable while a card is read, so a late answer must not end what is being typed.
test('a card that opens or closes late leaves the focus in the search of the tree', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const device = await create(m.AssetKind.DEVICE, 'edge-01', rack);
    await create(m.AssetKind.DEVICE, 'edge-02', rack);
    await page.setViewportSize(DESKTOP);
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    await expandRow(page, 'R07');
    await treeRow(page, 'R07').click();
    await expect(placeName(page)).toHaveText('R07');
    await expect(rowsOf(page)).toHaveCount(2);
    const field = await openFind(page);

    const card = await holdReads(page, 'read', device);
    await treeRow(page, 'edge-01').click();
    await card.arrived;
    await field.click();
    await page.keyboard.type('edge');
    card.release();
    await expect(details(page).getByRole('heading', { name: 'edge-01', level: 2 })).toBeVisible();
    await expect(matches(page).getByRole('treeitem')).toHaveCount(2);
    await expect(field).toBeFocused();
    await page.keyboard.type('-02');
    await expect(field).toHaveValue('edge-02');
    await expect(matches(page).getByRole('treeitem')).toHaveCount(1);

    const list = await holdReads(page, 'query', rack);
    await page.goBack();
    await list.arrived;
    await field.click();
    await page.keyboard.press('Backspace');
    list.release();
    await expect(details(page)).toHaveCount(0);
    await expect(matches(page).getByRole('treeitem')).toHaveCount(2);
    await expect(field).toBeFocused();
    await page.keyboard.type('1');
    await expect(field).toHaveValue('edge-01');
  });
});

// The tree keeps the focus while the keyboard goes from row to row, so the control alone does not
// tell that the person has gone on. A second click on the same row still waits for its card.
test('a late card leaves the keyboard on the row of the tree it has gone to', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const device = await create(m.AssetKind.DEVICE, 'edge-01');
    await create(m.AssetKind.DEVICE, 'edge-02');
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    const heading = (name: string) =>
      details(page).getByRole('heading', { name, exact: true, level: 2 });

    const card = await holdReads(page, 'read', device);
    await treeRow(page, 'edge-01').click();
    await card.arrived;
    await page.keyboard.press('ArrowDown');
    const active = resourceTree(page).locator('.resource-row.active');
    await expect(active).toHaveAttribute('title', 'edge-02');
    card.release();
    await expect(heading('edge-01')).toBeVisible();
    await expect(resourceTree(page)).toBeFocused();
    expect(await page.evaluate(() => window.scrollY)).toBe(0);
    await page.keyboard.press('Enter');
    await expect(heading('edge-02')).toBeFocused();

    const again = await holdReads(page, 'read', device);
    await treeRow(page, 'edge-01').dblclick();
    await again.arrived;
    again.release();
    await expect(heading('edge-01')).toBeFocused();
  });
});

// The field waits for a pause in the typing, and searches at once when it loses the focus. The
// rows that have just received the focus then go away, and must not take the keyboard with them.
test('the keyboard goes on when the search changes the rows under it', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const device = await create(m.AssetKind.DEVICE, 'edge-01');
    await create(m.AssetKind.DEVICE, 'edge-02');
    await create(m.AssetKind.DEVICE, 'edge-03');
    await create(m.AssetKind.DEVICE, 'core-01', rack);
    await create(m.AssetKind.PORT, 'uplink', device);
    await page.setViewportSize(DESKTOP);
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    const heading = (name: string) =>
      details(page).getByRole('heading', { name, exact: true, level: 2 });
    const field = await openFind(page);
    const search = async (text: string) => {
      await field.click();
      await page.keyboard.press('ControlOrMeta+a');
      await page.keyboard.type(text);
    };
    await expandRow(page, 'edge-01');
    await treeRow(page, 'uplink').click();
    await expect(heading('uplink')).toBeFocused();

    // Its row is neither among the matches nor in the list, so the search itself goes on.
    await search('edge-02');
    await page.goBack();
    await expect(details(page)).toHaveCount(0);
    await expect(matches(page).getByRole('treeitem')).toHaveCount(1);
    await expect(field).toBeFocused();
    await expect(field).toHaveValue('edge-02');

    await search('edge-03');
    await page.keyboard.press('ArrowDown');
    await expect(matches(page)).toBeFocused();
    await expect(matches(page).locator('.resource-row.active')).toHaveAttribute('title', 'edge-03');
    await page.keyboard.press('Enter');
    await expect(heading('edge-03')).toBeFocused();

    // Tab goes over the button that clears the field.
    await search('core');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await expect(matches(page)).toBeFocused();
    await expect(matches(page).locator('.resource-row.active')).toHaveAttribute('title', 'core-01');

    // Its list has a row of it, the matches of another search have none.
    await search('edge-02');
    await page.goBack();
    await expect(details(page)).toHaveCount(0);
    await expect(
      rowsOf(page).filter({ hasText: 'edge-03' }).getByRole('button', { name: 'edge-03' }),
    ).toBeFocused();

    // The clock of the page stands still, so only the click itself can end the pause in the typing.
    await page.clock.install();
    const clickWhileTyping = async (text: string, target: Locator) => {
      await page.clock.pauseAt(await page.evaluate(() => Date.now() + 1000));
      await search(text);
      await target.click();
      await page.clock.resume();
    };
    await field.fill('');
    await expect(treeRow(page, 'R07')).toBeVisible();
    await clickWhileTyping('edge', treeRow(page, 'R07'));
    await expect(placeName(page)).toHaveText('R07');
    await expect(matches(page)).toBeFocused();

    await field.fill('');
    const collapse = treeRow(page, 'edge-01').getByRole('button');
    await expect(collapse).toBeVisible();
    await clickWhileTyping('edge', collapse);
    await expect(matches(page).getByRole('treeitem')).toHaveCount(3);
    await expect(matches(page)).toBeFocused();
  });
});

// The search of the tree does not change the address, so the list that was asked for still arrives.
test('a list that arrives late leaves the person in the search of the tree', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const device = await create(m.AssetKind.DEVICE, 'edge-01', rack);
    await create(m.AssetKind.PORT, 'uplink', device);
    // Two full pages, so that the second one is as long as the first.
    for (let at = 1; at <= 49; at++)
      await create(m.AssetKind.DEVICE, `host-${String(at).padStart(2, '0')}`, rack);
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    await expandRow(page, 'R07');
    await treeRow(page, 'R07').click();
    await expect(placeName(page)).toHaveText('R07');
    await expect(rowsOf(page)).toHaveCount(25);
    const field = await openFind(page);
    const next = page.getByRole('button', { name: 'Next page' });
    const secondPage = rowsOf(page).getByRole('button', { name: 'host-49', exact: true });
    const scrollY = () => page.evaluate(() => window.scrollY);
    /** The browser itself moves a page that has become too short for its place. */
    const lowest = () =>
      page.evaluate(() => document.documentElement.scrollHeight - window.innerHeight);
    const typeInstead = async (list: Awaited<ReturnType<typeof holdReads>>, text: string) => {
      await list.arrived;
      await field.click();
      await page.keyboard.type(text);
      const before = await scrollY();
      list.release();
      return before;
    };

    // Without anything else done, the next page starts at its top and has the keyboard.
    await next.click();
    await expect(secondPage).toBeVisible();
    await expect(page.locator('.inventory-results')).toBeFocused();
    await page.goBack();
    await expect(secondPage).toHaveCount(0);

    const turned = await holdReads(page, 'query', rack);
    await next.click();
    const before = await typeInstead(turned, 'host-0');
    await expect(secondPage).toBeVisible();
    await expect(matches(page).getByRole('treeitem')).toHaveCount(9);
    await expect(field).toBeFocused();
    expect(await scrollY()).toBe(Math.min(before, await lowest()));
    await page.keyboard.type('7');
    await expect(field).toHaveValue('host-07');

    await field.fill('');
    await treeRow(page, 'edge-01').click();
    await expect(placeName(page)).toHaveText('edge-01');
    const level = currentPlace(page).getByRole('button', { name: 'R07' });
    await level.click();
    await expect(placeName(page)).toHaveText('R07');
    await expect(currentPlace(page).locator('[aria-current]')).toBeFocused();

    await treeRow(page, 'edge-01').click();
    await expect(placeName(page)).toHaveText('edge-01');
    const chosen = await holdReads(page, 'query', rack);
    await level.click();
    await typeInstead(chosen, 'host-1');
    await expect(rowsOf(page)).toHaveCount(25);
    await expect(matches(page).getByRole('treeitem')).toHaveCount(10);
    await expect(field).toBeFocused();
    await expect(field).toHaveValue('host-1');
  });
});

// The wheel leaves the focus where it was, so only the scroll itself tells that the person has
// moved. What they scrolled before they went back must not count.
test('a late return to a list leaves the page where the person has scrolled it', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    for (let at = 1; at <= 25; at++)
      await create(m.AssetKind.DEVICE, `host-${String(at).padStart(2, '0')}`, rack);
    await page.setViewportSize({ width: 1440, height: 720 });
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    await treeRow(page, 'R07').click();
    await expect(rowsOf(page)).toHaveCount(25);
    const scrollY = () => page.evaluate(() => window.scrollY);
    const opener = rowsOf(page).getByRole('button', { name: 'host-25', exact: true });
    // The wheel scrolls smoothly, and what is left of it would still move the page after Back.
    // The browser ends a scroll of its own after Back too, so only an end at the top counts.
    const wheelToTop = async () => {
      await expect.poll(scrollY).toBeGreaterThan(0);
      const ended = await page.evaluateHandle(() => ({
        scroll: new Promise<void>((done) =>
          document.addEventListener('scrollend', () => window.scrollY === 0 && done()),
        ),
      }));
      await page.mouse.move(700, 400);
      await page.mouse.wheel(0, -10_000);
      await ended.evaluate(({ scroll }) => scroll);
      expect(await scrollY()).toBe(0);
    };
    const openCard = async () => {
      await opener.scrollIntoViewIfNeeded();
      const left = await scrollY();
      expect(left).toBeGreaterThan(0);
      await opener.click();
      await expect(details(page).getByRole('heading', { name: 'host-25', level: 2 })).toBeFocused();
      return left;
    };

    const left = await openCard();
    await wheelToTop();
    await page.goBack();
    await expect(details(page)).toHaveCount(0);
    await expect(opener).toBeFocused();
    await expect.poll(scrollY).toBe(left);

    const returnWhileScrolling = async () => {
      await openCard();
      const list = await holdReads(page, 'query', rack);
      await page.goBack();
      await list.arrived;
      await wheelToTop();
      list.release();
      await expect(details(page)).toHaveCount(0);
      await expect(opener).toBeFocused();
      expect(await scrollY()).toBe(0);
      await page.unroute(CALLS);
    };
    await returnWhileScrolling();

    // A live change moves the rows of the tree in the same moment. The browser is free to report
    // the two scrolls in either order, so the one of the tree is reported right after the wheel.
    await resourceTree(page).evaluate((element) => {
      const report = () => element.dispatchEvent(new Event('scroll'));
      window.addEventListener('wheel', report, { passive: true });
    });
    await returnWhileScrolling();
  });
});

// The card arrives before its list, which is empty for a resource without contents. The page then
// becomes shorter and moves under the card.
test('a card opened from the end of a long list shows its name and its way out', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const devices: AssetRef[] = [];
    for (let at = 1; at <= 25; at++)
      devices.push(await create(m.AssetKind.DEVICE, `host-${String(at).padStart(2, '0')}`, rack));
    await page.setViewportSize({ width: 1440, height: 720 });
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    await expandRow(page, 'R07');
    await treeRow(page, 'R07').click();
    await expect(rowsOf(page)).toHaveCount(25);
    const scrollY = () => page.evaluate(() => window.scrollY);
    const opener = rowsOf(page).getByRole('button', { name: 'host-25', exact: true });
    const opened = async (name: string, device: AssetRef, open: () => Promise<void>) => {
      await opener.scrollIntoViewIfNeeded();
      const left = await scrollY();
      expect(left).toBeGreaterThan(0);
      const list = await holdReads(page, 'query', device);
      await open();
      await list.arrived;
      const heading = details(page).getByRole('heading', { name, exact: true, level: 2 });
      await expect(heading).toBeFocused();
      list.release();
      await expect(rowsOf(page)).toHaveCount(0);
      await expect(heading).toBeFocused();
      await expect(heading).toBeInViewport({ ratio: 1 });
      await expect(details(page).getByRole('button', { name: 'Close' })).toBeInViewport({
        ratio: 1,
      });
      await page.goBack();
      await expect(details(page)).toHaveCount(0);
      await expect.poll(scrollY).toBe(left);
    };
    await opened('host-25', devices[24], () => opener.click());
    await opened('host-02', devices[1], () => treeRow(page, 'host-02').click());
    await opened('host-03', devices[2], async () => {
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('Enter');
    });
  });
});

test('a place that the tree is still opening does not take the keyboard back', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const device = await create(m.AssetKind.DEVICE, 'edge-01');
    await create(m.AssetKind.DEVICE, 'edge-02');
    await create(m.AssetKind.PORT, 'uplink', device);
    await page.setViewportSize(DESKTOP);
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    await expect(treeRow(page, 'edge-02')).toBeVisible();
    await (await openFind(page)).fill('uplink');
    await treeRow(page, 'uplink', matches(page)).click();
    await expect(details(page).getByRole('heading', { name: 'uplink', level: 2 })).toBeFocused();

    // Without the search the tree opens the way to the port that was found.
    const level = await holdReads(page, 'browse', device);
    await (await openFind(page)).fill('');
    await level.arrived;
    await resourceTree(page).focus();
    await page.keyboard.press('End');
    const active = resourceTree(page).locator('.resource-row.active');
    await expect(active).toHaveAttribute('title', 'edge-02');
    level.release();
    await expect(treeRow(page, 'uplink')).toBeVisible();
    await expect(active).toHaveAttribute('title', 'edge-02');
  });
});

test('changes appear in the open branches without a refresh', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const server = await create(m.AssetKind.DEVICE, 'Old name', rack);
    await page.setViewportSize(DESKTOP);
    await page.goto(url);
    await expandRow(page, 'R07');
    await expect(treeRow(page, 'Old name')).toBeVisible();
    await create(m.AssetKind.DEVICE, 'Added later', rack);
    await expect(treeRow(page, 'Added later')).toBeVisible();
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        target: server,
        expected: 1n,
        kind: m.AssetKind.DEVICE,
        changes: [textField('name', 'New name')],
      }),
    });
    await expect(treeRow(page, 'New name')).toBeVisible();
    await expect(treeRow(page, 'Old name')).toHaveCount(0);
  });
});

test('a live rename keeps the first visible device in place without changing the count', async ({
  page,
}) => {
  // Browsers without native scroll anchoring must keep the same resource in view too.
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const first = await create(m.AssetKind.DEVICE, 'edge-00');
    for (let i = 1; i < 24; i++)
      await create(m.AssetKind.DEVICE, `edge-${String(i).padStart(2, '0')}`);
    await page.setViewportSize({ width: 1280, height: 600 });
    await page.goto(url);
    await page.addStyleTag({ content: '[role="tree"] { overflow-anchor: none }' });
    const tree = resourceTree(page);
    await expect(treeRow(page, 'edge-00')).toBeInViewport();
    await tree.hover();
    await page.mouse.wheel(0, 8 * 32);
    await expect.poll(() => tree.evaluate((element) => element.scrollTop)).toBe(8 * 32);
    const kept = treeRow(page, 'edge-08');
    await expect(kept).toBeInViewport({ ratio: 1 });
    await expect(treeRow(page, 'edge-00')).not.toBeInViewport();
    const top = async () => (await kept.boundingBox())?.y;
    const before = await top();
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        target: first,
        expected: 1n,
        kind: m.AssetKind.DEVICE,
        changes: [textField('name', 'edge-10b')],
      }),
    });
    await expect(treeRow(page, 'edge-10b')).toBeInViewport();
    await expect.poll(top, { timeout: 5000 }).toBe(before);
  });
});

test('a place that may not be read is neither shown nor mentioned', async ({ page }) => {
  const dir = await mkdtemp(join(tmpdir(), 'omloom-hidden-place-'));
  try {
    const kept = join(dir, 'data');
    const chassis = await withFieldHost(
      async (url) => {
        const { m, create } = workspaceClient(url);
        const rack = await create(m.AssetKind.RACK, 'Private rack');
        const device = await create(m.AssetKind.DEVICE, 'Open server', rack);
        await create(m.AssetKind.PORT, 'eth0', device);
        return device;
      },
      { kept },
    );
    const grants = join(dir, 'grants.json');
    const kinds = ['ASSET_KIND_DEVICE', 'ASSET_KIND_PORT'];
    await writeFile(
      grants,
      JSON.stringify([
        {
          selection: { scope: 'kinds', kinds },
          read: { mode: 'all' },
          write: { mode: 'all' },
          writable: true,
        },
      ]),
    );
    await withFieldHost(
      async (url) => {
        await page.setViewportSize(DESKTOP);
        await page.goto(`${url}/#/?branch=${chassis.assetId}&branchInc=${chassis.incarnation}`);
        await expect(currentPlace(page).locator('[aria-current]')).toHaveText('Open server');
        await expect(treeRow(page, 'Open server')).toHaveAttribute('aria-level', '1');
        await (await openFind(page)).fill('Open');
        await expect(treeRow(page, 'Open server', matches(page))).toContainText('Place not known');
        await expect(page.getByText('Private rack')).toHaveCount(0);
      },
      { kept, command: ['target/debug/omloom-dev', '--grants', grants] },
    );
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('on a phone the tree is a screen that Back leaves without a trace', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const site = await create(m.AssetKind.SITE, 'Main site');
    const rack = await create(m.AssetKind.RACK, 'R07', site);
    await create(m.AssetKind.DEVICE, 'Server', rack);
    await page.setViewportSize(PHONE);
    await page.goto(url);
    const browse = treeEntry(page);
    const here = placeName(page);
    // The words look like one button with the icon, and are.
    await expect(browse).toHaveAccessibleName(
      'All permitted infrastructure, browse the resource tree',
    );
    expect((await browse.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await here.click();
    await treeRow(page, 'Main site').click();
    await expect(resourceTree(page)).toHaveCount(0);
    await expect(here).toHaveText('Main site');
    await expect(browse).toBeFocused();

    const address = page.url();
    await here.click();
    expect(page.url()).toBe(address);
    await expect(treeRow(page, 'Main site')).toHaveAttribute('aria-current', 'true');
    await page.goBack();
    await expect(resourceTree(page)).toHaveCount(0);
    // The browser has already stepped back when the router puts the address in place again.
    await expect(page).toHaveURL(address);
    await expect(browse).toBeFocused();

    await browse.click();
    await expandRow(page, 'Main site');
    const contents = await holdReads(page, 'query', rack);
    await treeRow(page, 'R07').click();
    await expect(here).toHaveText('R07');
    await contents.arrived;
    await browse.click();
    await page.getByRole('dialog').getByRole('button', { name: 'Back', exact: true }).click();
    await expect(browse).toBeFocused();
    // The list of the earlier choice arrives late and leaves the focus where the person is.
    contents.release();
    await expect(rowsOf(page)).toHaveCount(1);
    await expect(rowsOf(page)).toContainText('Server');
    await expect(page.getByRole('progressbar')).toHaveCount(0);
    await expect(browse).toBeFocused();
    await browse.click();
    // It opens at the current place, not at the top.
    await expect(treeRow(page, 'R07')).toHaveClass(/active/);
    await page.getByRole('dialog').getByRole('button', { name: 'Back', exact: true }).click();
    await expect(browse).toBeFocused();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
  });
});

for (const size of [DESKTOP, PHONE])
  test(`a card without contents leads to those of its holder at ${size.width}px`, async ({
    page,
  }) => {
    // The step beside a port must not end in its empty level when its switch was meant.
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const racks: AssetRef[] = [];
      for (const name of ['R07', 'R08']) racks.push(await create(m.AssetKind.RACK, name));
      const device = await create(m.AssetKind.DEVICE, 'edge-12', racks[0]);
      await create(m.AssetKind.PORT, 'Gi1/0/24', device);
      const port = await create(m.AssetKind.PORT, 'Gi1/0/25', device);
      const scope = racks.map((it) => `scope=${it.assetId}&scopeInc=${it.incarnation}`).join('&');
      const contentsOf = (name: string) =>
        page.getByRole('button', { name: `Contents of ${name}`, exact: true });
      await page.setViewportSize(size);
      await page.goto(`${url}/#/?${scope}`);
      if (size === PHONE) await treeEntry(page).click();
      await (await openFind(page)).fill('Gi1/0/25');
      await matches(page).getByRole('treeitem').click();
      await expect(details(page)).toBeVisible();
      await expect(contentsOf('Gi1/0/25')).toHaveCount(0);
      // The name says whose contents these are, so it has to be readable in full.
      const label = contentsOf('edge-12').locator('.ellipsis');
      expect(await label.evaluate((it) => it.scrollWidth <= it.clientWidth)).toBe(true);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await contentsOf('edge-12').click();
      await expect(placeName(page)).toHaveText('edge-12');
      await expect(rowsOf(page)).toHaveCount(2);

      // The port itself can still be entered, to put the first thing into it.
      await page.goBack();
      await expect(details(page)).toBeVisible();
      await page.getByRole('button', { name: 'Other contents', exact: true }).click();
      await page.locator('.q-menu').getByText('Contents of Gi1/0/25', { exact: true }).click();
      await expect(placeName(page)).toHaveText('Gi1/0/25');
      await expect(rowsOf(page)).toHaveCount(0);

      // A rack leads into itself, and a direct address knows as much as a choice in the tree.
      const card = ({ assetId, incarnation }: AssetRef) =>
        `${url}/#/?asset=${assetId}&incarnation=${incarnation}`;
      await page.goto(card(racks[0]));
      await contentsOf('R07').click();
      await expect(rowsOf(page)).toHaveCount(1);
      await page.goto(card(port));
      await expect(contentsOf('edge-12')).toBeVisible();

      // Once something is in it, the card leads into it.
      await create(m.AssetKind.INTERFACE, 'Vlan10', port);
      await expect(contentsOf('Gi1/0/25')).toBeVisible();
      await expect(contentsOf('edge-12')).toHaveCount(0);
    });
  });

test('a failed local list is not an empty filter result on a phone', async ({ page }) => {
  // The card can arrive even when the separate request for its contents fails.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    await create(m.AssetKind.DEVICE, 'edge-07', rack);
    await page.setViewportSize(PHONE);
    await page.route(CALLS, (route) => {
      const { command } = sentRequest(route);
      return command.oneofKind === 'query' && command.query.focus?.assetId === rack.assetId
        ? route.abort('failed')
        : route.continue();
    });
    await page.goto(
      `${url}/#/?localSearch=absent&asset=${rack.assetId}&incarnation=${rack.incarnation}`,
    );
    const local = page.getByRole('region', { name: 'Local resources', exact: true });
    const reload = page.getByRole('button', { name: 'Reload selection', exact: true });
    await expect(reload).toBeVisible();
    await expect(local).toContainText('Only matching: “absent”');
    await expect(page.getByRole('progressbar')).toHaveCount(0);
    expect(await local.innerText()).not.toContain('Nothing here matches.');
    await page.unroute(CALLS);
    await reload.click();
    await expect(local).toContainText('Nothing here matches.');
    await expect(reload).toHaveCount(0);
  });
});

for (const size of [DESKTOP, PHONE])
  test(`a saved selection inside a rack shows its matches again at ${size.width}px`, async ({
    page,
  }) => {
    // A saved view keeps the rack as an opened card, so its list has to be one clear step away.
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const rack = await create(m.AssetKind.RACK, 'R07');
      for (const name of ['edge-07', 'core-01']) await create(m.AssetKind.DEVICE, name, rack);
      await create(m.AssetKind.DEVICE, 'edge-99');
      const query: Partial<Query> = { focus: rack, search: 'edge', columns: ['name'], limit: 25 };
      await rpc({
        oneofKind: 'saveView',
        saveView: m.SaveView.create({
          view: { name: 'Edges of R07', query: m.Query.create(query) },
        }),
      });
      await page.setViewportSize(size);
      await page.goto(url);
      await openSavedView(page, 'Edges of R07');
      await expect(details(page).getByRole('heading', { name: 'R07', exact: true })).toBeVisible();
      if (size === PHONE) {
        const local = page.getByRole('region', { name: 'Local resources', exact: true });
        await expect(local).toContainText('Only matching: “edge”');
        await expect(local.getByRole('button', { name: 'core-01', exact: true })).toHaveCount(0);
        await local.getByRole('button', { name: 'Show all local resources', exact: true }).click();
        await expect(local.getByRole('button', { name: 'core-01', exact: true })).toBeVisible();
        await expect(local).not.toContainText('Only matching');
        await page.goBack();
        await expect(local).toContainText('Only matching: “edge”');
      }
      await page.getByRole('button', { name: 'Matching contents of R07', exact: true }).click();
      await expect(placeName(page)).toHaveText('R07');
      await expect(rowsOf(page)).toHaveCount(1);
      await expect(rowsOf(page)).toContainText('edge-07');
      await expect(page.getByLabel('Search inventory', { exact: true })).toHaveValue('edge');
    });
  });

test('a saved branch keeps its filter of unplaced resources', async ({ page }) => {
  // The rack holds only placed devices, so opening the view again must not list them.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    await create(m.AssetKind.DEVICE, 'edge-07', rack);
    await page.setViewportSize(DESKTOP);
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    await treeRow(page, 'R07').click();
    await expect(rowsOf(page)).toHaveCount(1);
    const unplaced = page.getByRole('checkbox', { name: 'Unplaced', exact: true });
    await unplaced.click();
    const total = page.getByText('0 resources', { exact: true });
    await expect(total).toBeVisible();
    await page.getByRole('button', { name: 'Save view', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Name', { exact: true }).fill('Unplaced of R07');
    await dialog.getByRole('button', { name: 'Save personal view', exact: true }).click();
    await expect(dialog).toBeHidden();

    await page.goto(url);
    await expect(treeRow(page, 'R07')).toBeVisible();
    await openSavedView(page, 'Unplaced of R07');
    await expect(placeName(page)).toHaveText('R07');
    const asSaved = async () => {
      await expect(unplaced).toBeChecked();
      await expect(total).toBeVisible();
      await expect(rowsOf(page)).toHaveCount(0);
      await expect(details(page)).toHaveCount(0);
    };
    await asSaved();

    await unplaced.click();
    await expect(rowsOf(page)).toHaveCount(1);
    await page.getByRole('button', { name: 'Reset adjustments', exact: true }).click();
    await expect(placeName(page)).toHaveText('R07');
    await asSaved();
  });
});

for (const size of [DESKTOP, PHONE])
  test(`Back returns the focus to the very row at ${size.width}px`, async ({ page }) => {
    // Two rows have the same name, so the name alone would lead to the first of them.
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      await create(m.AssetKind.DEVICE, 'edge-07');
      await create(m.AssetKind.DEVICE, 'edge-07');
      await page.setViewportSize(size);
      await page.goto(url);
      const second = rowsOf(page).nth(1);
      // Nothing but the identity tells them apart.
      const opener = second.getByRole('button', { name: /^edge-07, [0-9a-f]{8}$/ });
      await opener.click();
      await expect(details(page)).toBeVisible();
      await page.goBack();
      await expect(details(page)).toHaveCount(0);
      await expect(opener).toBeFocused();
      await opener.click();
      await expect(details(page)).toBeVisible();
      // A change draws the list anew behind the open card.
      await create(m.AssetKind.DEVICE, 'zeta');
      await details(page)
        .getByRole('button', { name: 'Close resource details', exact: true })
        .click();
      await expect(opener).toBeFocused();
    });
  });

test('devices that look alike are told apart in sight before one is chosen on a phone', async ({
  page,
}) => {
  // Only a screen reader was told which is which, so the eye had to guess.
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const alike = [
      await create(m.AssetKind.DEVICE, 'EDGE', rack),
      await create(m.AssetKind.DEVICE, 'EDGE', rack),
    ];
    const lower = await create(m.AssetKind.DEVICE, 'edge', rack);
    // The rows of these two differ in their descriptions already.
    const described: AssetRef[] = [];
    for (const description of ['Upper switch', 'Lower switch']) {
      const changes = [textField('name', 'core'), textField('description', description)];
      const write = m.Write.create({ kind: m.AssetKind.DEVICE, parent: rack, changes });
      described.push((await rpc({ oneofKind: 'write', write }, rack)).mutation.targets[0]);
    }
    const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
    const row = ({ assetId }: AssetRef) =>
      page
        .getByRole('region', { name: 'Inventory', exact: true })
        .locator(`[data-resource*="${assetId}"]`);

    await page.setViewportSize(PHONE);
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    await rowsOf(page).first().waitFor();
    await treeEntry(page).click();
    await treeRow(page, 'R07').click();
    await expect(placeName(page)).toHaveText('R07');
    await expect(rowsOf(page)).toHaveCount(5);
    const expectTold = async () => {
      for (const target of alike) {
        const words = row(target).getByText(endOf(target), { exact: true });
        await expect(words).toHaveCount(1);
        await words.scrollIntoViewIfNeeded();
        await expect(words).toBeInViewport({ ratio: 1 });
      }
      for (const target of [lower, ...described])
        await expect(row(target)).not.toContainText(endOf(target));
    };
    await expectTold();

    const [first, second] = alike as [AssetRef, AssetRef];
    await page.getByRole('button', { name: 'Select', exact: true }).click();
    await expectTold();
    await row(second).getByRole('checkbox').click();
    await expect(row(second).getByRole('checkbox')).toBeChecked();
    await expect(row(first).getByRole('checkbox')).not.toBeChecked();
    await page.getByRole('button', { name: 'Cancel selection', exact: true }).click();

    const opener = row(second).getByRole('button', { name: `EDGE, ${endOf(second)}`, exact: true });
    await opener.click();
    await expect(page).toHaveURL(new RegExp(`asset=${second.assetId}`));
    await expect(details(page)).toBeVisible();
    await page.goBack();
    await expect(details(page)).toHaveCount(0);
    // After a click the focus can be on a part of the button.
    await expect(row(second).locator(':focus')).toHaveCount(1);
    await expectTold();

    // The card of the rack lists the same devices.
    await page.getByRole('button', { name: 'Open card', exact: true }).click();
    const local = page.getByRole('region', { name: 'Local resources', exact: true });
    await expect(local.getByText('device', { exact: true })).toHaveCount(1);
    for (const target of alike)
      await expect(local.getByText(`device · ${endOf(target)}`, { exact: true })).toBeVisible();
    await local.getByRole('button', { name: `EDGE, ${endOf(second)}`, exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`asset=${second.assetId}`));
  });
});

for (const size of [DESKTOP, PHONE])
  test(`a device without a known place is not mistaken for its placed twin at ${size.width}px`, async ({
    page,
  }) => {
    // It has no place to be told by, so its name alone would stand for both. The mark of its
    // identity can also be the name of a rack, which then tells nothing about its own twin.
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
      const rack = await create(m.AssetKind.RACK, 'R07');
      const placed = await create(m.AssetKind.DEVICE, 'EDGE', rack);
      const loose = await create(m.AssetKind.DEVICE, 'EDGE');
      const namedAlike = await create(m.AssetKind.RACK, endOf(loose));
      const confusing = await create(m.AssetKind.DEVICE, 'EDGE', namedAlike);
      await page.setViewportSize(size);
      await page.goto(`${url}/#/?search=EDGE`);
      await expect(rowsOf(page)).toHaveCount(3);
      if (size === PHONE) await page.getByRole('button', { name: 'Select', exact: true }).click();
      const rowOf = ({ assetId }: AssetRef) =>
        page
          .getByRole('region', { name: 'Inventory', exact: true })
          .locator(`[data-resource*="${assetId}"]`);
      for (const [target, words] of [
        [placed, 'R07'],
        [loose, endOf(loose)],
        [confusing, endOf(confusing)],
      ] as const) {
        const row = rowOf(target);
        await expect(row.getByRole('checkbox')).toHaveAccessibleName(`Select EDGE, ${words}`);
        await expect(
          row.getByRole('button', { name: `EDGE, ${words}`, exact: true }),
        ).toBeVisible();
        if (size === PHONE)
          await expect(row.getByText(endOf(target), { exact: true })).toHaveCount(
            target === placed ? 0 : 1,
          );
      }

      const checkbox = (target: AssetRef) => rowOf(target).getByRole('checkbox');
      const expectChosen = async () => {
        await expect(checkbox(confusing)).toBeChecked();
        for (const target of [placed, loose]) await expect(checkbox(target)).not.toBeChecked();
      };
      await checkbox(confusing).click();
      await expectChosen();
      for (const target of [confusing, loose]) {
        await rowOf(target)
          .getByRole('button', { name: `EDGE, ${endOf(target)}`, exact: true })
          .click();
        await expect(page).toHaveURL(new RegExp(`asset=${target.assetId}`));
        await expect(details(page)).toBeVisible();
        await page.goBack();
        await expect(details(page)).toHaveCount(0);
        await expect(rowOf(target).locator(':focus')).toHaveCount(1);
        await expectChosen();
      }
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`a description like the mark of a twin does not stand for it in the tree at ${size.width}px`, async ({
    page,
  }) => {
    // Both rows, their buttons and the way to the opened device would read the same.
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
      const rack = await create(m.AssetKind.RACK, 'R07');
      const described = async (description: string): Promise<AssetRef> => {
        const changes = [textField('name', 'EDGE'), textField('description', description)];
        const write = m.Write.create({ kind: m.AssetKind.DEVICE, parent: rack, changes });
        return (await rpc({ oneofKind: 'write', write }, rack)).mutation.targets[0];
      };
      const plain = await create(m.AssetKind.DEVICE, 'EDGE', rack);
      const confusing = await described(endOf(plain));
      const clear = await described('Lower switch');
      const twins = [
        [plain, endOf(plain)],
        [confusing, endOf(confusing)],
        [clear, 'Lower switch'],
      ] as const;
      // The buttons that open a branch have to differ too.
      for (const [target] of twins) await create(m.AssetKind.PORT, 'uplink', target);
      await page.setViewportSize(size);
      await page.goto(url);
      const phone = size === PHONE;
      if (phone) await treeEntry(page).click();
      await expandRow(page, 'R07');
      for (const [at, [target, words]] of twins.entries()) {
        if (at && phone) await treeEntry(page).click();
        const row = resourceTree(page).getByRole('treeitem', {
          name: `EDGE, device, ${words}`,
          exact: true,
        });
        await expect(row).toContainText(`EDGE · ${words}`);
        await expect(
          row.getByRole('button', { name: `Expand EDGE, ${words}`, exact: true }),
        ).toBeVisible();
        await row.click();
        await expect(page).toHaveURL(new RegExp(`branch=${target.assetId}`));
        await expect(currentPlace(page).locator('.place-words').last()).toHaveText(`· ${words}`);
      }
      if (phone) await treeEntry(page).click();
      await (await openFind(page)).fill('EDGE');
      await expect(matches(page).getByRole('treeitem')).toHaveCount(3);
      for (const [, words] of twins)
        await expect(
          matches(page).getByRole('treeitem', { name: `EDGE, device, ${words}, R07`, exact: true }),
        ).toBeVisible();
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`the way to a twin opened without the tree does not carry the mark of the other at ${size.width}px`, async ({
    page,
  }) => {
    // The way knows only the description, which here reads like the mark of the other twin.
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
      const rack = await create(m.AssetKind.RACK, 'R07');
      const described = async (description: string): Promise<AssetRef> => {
        const changes = [textField('name', 'EDGE'), textField('description', description)];
        const write = m.Write.create({ kind: m.AssetKind.DEVICE, parent: rack, changes });
        return (await rpc({ oneofKind: 'write', write }, rack)).mutation.targets[0];
      };
      const plain = await create(m.AssetKind.DEVICE, 'EDGE', rack);
      const confusing = await described(endOf(plain));
      const clear = await described('Lower switch');
      const ports = new Map<AssetRef, AssetRef>();
      for (const device of [plain, confusing, clear])
        ports.set(device, await create(m.AssetKind.PORT, 'uplink', device));
      await page.setViewportSize(size);
      const phone = size === PHONE;
      const rowOf = ({ assetId }: AssetRef) =>
        page
          .getByRole('region', { name: 'Inventory', exact: true })
          .locator(`[data-resource*="${assetId}"]`);
      const words = currentPlace(page).locator('.place-words');
      const expectWay = async (target: AssetRef, own: string, all = own) => {
        await expect(page).toHaveURL(new RegExp(`asset=${target.assetId}`));
        await expect(details(page)).toBeVisible();
        await expect(words).toHaveText(`· ${own}`);
        await expect(words).toHaveAttribute('title', all);
      };
      const expectSaid = async (own: string) => {
        if (phone)
          await expect(treeEntry(page)).toHaveAccessibleName(
            `EDGE, ${own}, browse the resource tree`,
          );
      };
      const confused = `${endOf(confusing)} · ${endOf(plain)}`;

      await page.goto(`${url}/#/?search=EDGE`);
      await expect(rowsOf(page)).toHaveCount(3);
      for (const [target, own, all] of [
        [confusing, endOf(confusing), confused],
        [plain, endOf(plain), endOf(plain)],
        [clear, 'Lower switch', 'Lower switch'],
      ] as const) {
        // The way goes on with what the row says and shows.
        await expect(rowOf(target).getByText(own).first()).toBeVisible();
        await rowOf(target)
          .getByRole('button', { name: `EDGE, ${own}`, exact: true })
          .click();
        await expectWay(target, own, all);
        await expectSaid(own);
        await page.goBack();
        await expect(details(page)).toHaveCount(0);
        await expect(rowsOf(page)).toHaveCount(3);
      }
      await page.goForward();
      await expectWay(clear, 'Lower switch');
      await page.goBack();
      await expect(details(page)).toHaveCount(0);

      // The menu of several roots tells them apart on its own. A new page has seen no list of them.
      const scope = new URLSearchParams();
      for (const { assetId, incarnation } of [plain, confusing, clear]) {
        scope.append('scope', assetId);
        scope.append('scopeInc', incarnation);
      }
      await page.goto('about:blank');
      await page.goto(`${url}/#/?${scope}`);
      await page.getByRole('button', { name: '3 selected roots' }).click();
      await page
        .getByRole('button', { name: `EDGE R07 · ${endOf(confusing)}`, exact: true })
        .click();
      await expectWay(confusing, endOf(confusing), confused);
      await expectSaid(endOf(confusing));

      // The owner of a port is told like the device itself.
      await page.goto('about:blank');
      await page.goto(`${url}/#/?search=uplink`);
      await expect(rowsOf(page)).toHaveCount(3);
      const port = ports.get(confusing)!;
      await rowOf(port)
        .getByRole('button', { name: /^uplink/ })
        .click();
      await expectWay(port, endOf(confusing), confused);
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`the way keeps the mark that a list gave to an equal title at ${size.width}px`, async ({
    page,
  }) => {
    // The person has chosen a row by what it shows: its kind, its description or, where nothing
    // else differs, its identity. The way must neither lose that nor name something unseen.
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
      const phone = size === PHONE;
      const words = currentPlace(page).locator('.place-words');
      const expectWay = async (target: AssetRef, name: string, own: string, all = own) => {
        await expect(page).toHaveURL(new RegExp(`asset=${target.assetId}`));
        await expect(placeName(page)).toHaveText(name);
        await expect(words).toHaveText(`· ${own}`);
        await expect(words).toHaveAttribute('title', all);
      };
      const cidr = '192.0.2.0/24';
      const prefix = async (named: { name?: string } = {}): Promise<AssetRef> => {
        const kind = m.AssetKind.PREFIX;
        const sharing = m.SharedUse.EXCLUSIVE;
        const network = m.Network.create({ kind, cidr, sharing, ...named });
        return (await rpc({ oneofKind: 'network', network })).mutation.targets[0];
      };
      const prefixes = [await prefix(), await prefix({ name: cidr })];
      const rack = await create(m.AssetKind.RACK, 'R07');
      const described = async (description: string): Promise<AssetRef> => {
        const changes = [textField('name', 'EDGE'), textField('description', description)];
        const write = m.Write.create({ kind: m.AssetKind.DEVICE, parent: rack, changes });
        return (await rpc({ oneofKind: 'write', write }, rack)).mutation.targets[0];
      };
      const devices = [
        [await described('Upper switch'), 'Upper switch'],
        [await described('Lower switch'), 'Lower switch'],
      ] as const;

      await page.setViewportSize(size);
      const list = page.getByRole('region', { name: 'Inventory', exact: true });
      const open = (name: string, target: AssetRef, own = endOf(target), within = list) =>
        within.getByRole('button', { name: `${name}, ${own}`, exact: true }).click();
      const row = ({ assetId }: AssetRef) => list.locator(`[data-resource*="${assetId}"]`);
      const back = async (target: AssetRef) => {
        await page.goBack();
        await expect(details(page)).toHaveCount(0);
        await expect(row(target).locator(':focus')).toHaveCount(1);
      };
      await page.goto(`${url}/#/?view=${m.View.NETWORK}&kind=${m.AssetKind.PREFIX}`);
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      await expect(rowsOf(page)).toHaveCount(2);
      for (const target of prefixes) {
        await open(cidr, target);
        await expectWay(target, cidr, endOf(target));
        await back(target);
      }

      const branch = `branch=${rack.assetId}&branchInc=${rack.incarnation}`;
      await page.goto(`${url}/#/?${branch}`);
      await expect(rowsOf(page)).toHaveCount(2);
      for (const [target, description] of devices) {
        await expect(row(target).getByText(description)).toBeVisible();
        await open('EDGE', target, description);
        await expectWay(target, 'EDGE', description);
        await back(target);
      }
      // Without that column a phone shows the identity beside the name.
      await page.goto(`${url}/#/?${branch}&columns=name`);
      await expect(row(devices[0][0])).not.toContainText('Upper switch');
      for (const [target, description] of devices) {
        await expect(row(target).getByText(endOf(target), { exact: true })).toBeVisible();
        await open('EDGE', target);
        await expectWay(target, 'EDGE', endOf(target), `${endOf(target)} · ${description}`);
        await back(target);
      }

      const site = await create(m.AssetKind.SITE, 'S1');
      const halls = [
        [await create(m.AssetKind.LOCATION, 'HALL', site), 'location'],
        [await create(m.AssetKind.RACK, 'HALL', site), 'rack'],
      ] as const;
      await page.goto(`${url}/#/?search=HALL`);
      await expect(rowsOf(page)).toHaveCount(2);
      for (const [target, kind] of halls) {
        if (phone) await expect(row(target)).not.toContainText(endOf(target));
        await open('HALL', target, kind);
        await expectWay(target, 'HALL', kind);
        await back(target);
      }
      if (!phone) return;

      // The card of the rack has a list of its own. A new page has not seen the other one.
      const card = `asset=${rack.assetId}&incarnation=${rack.incarnation}`;
      for (const [target, description] of devices) {
        await page.goto('about:blank');
        await page.goto(`${url}/#/?${card}`);
        const local = page.getByRole('region', { name: 'Local resources', exact: true });
        await open('EDGE', target, endOf(target), local);
        await expectWay(target, 'EDGE', endOf(target), `${endOf(target)} · ${description}`);
      }
      for (const [target, kind] of halls) {
        await page.goto('about:blank');
        await page.goto(`${url}/#/?asset=${site.assetId}&incarnation=${site.incarnation}`);
        const local = page.getByRole('region', { name: 'Local resources', exact: true });
        await expect(local.getByText(kind, { exact: true })).toBeVisible();
        await open('HALL', target, kind, local);
        await expectWay(target, 'HALL', kind);
      }
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`a name that reads like another one with its words is told apart at ${size.width}px`, async ({
    page,
  }) => {
    // A row says its name and what tells it from its twin, and a person can have recorded just
    // that as the name of a third resource.
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
      const rack = await create(m.AssetKind.RACK, 'R07');
      const described = async (description: string): Promise<AssetRef> => {
        const changes = [textField('name', 'EDGE'), textField('description', description)];
        const write = m.Write.create({ kind: m.AssetKind.DEVICE, parent: rack, changes });
        return (await rpc({ oneofKind: 'write', write }, rack)).mutation.targets[0];
      };
      const upper = await described('Upper switch');
      const lower = await described('Lower switch');
      const copied = await create(m.AssetKind.DEVICE, 'EDGE, Upper switch', rack);
      const marked = await create(m.AssetKind.DEVICE, `EDGE, ${endOf(upper)}`, rack);

      await page.setViewportSize(size);
      await page.goto(`${url}/#/?search=EDGE`);
      await expect(rowsOf(page)).toHaveCount(4);
      if (size === PHONE) await page.getByRole('button', { name: 'Select', exact: true }).click();
      const list = page.getByRole('region', { name: 'Inventory', exact: true });
      for (const [target, name] of [
        [upper, `EDGE, Upper switch, ${endOf(upper)}`],
        [lower, 'EDGE, Lower switch'],
        [copied, `EDGE, Upper switch, ${endOf(copied)}`],
        [marked, `EDGE, ${endOf(upper)}`],
      ] as const) {
        const row = list.locator(`[data-resource*="${target.assetId}"]`);
        await expect(row.getByRole('button', { name, exact: true })).toBeVisible();
        await expect(row.getByRole('checkbox')).toHaveAccessibleName(`Select ${name}`);
      }
      if (size !== PHONE) return;

      // The card of the rack tells its devices by their identities, which can be copied as well.
      await page.goto(`${url}/#/?asset=${rack.assetId}&incarnation=${rack.incarnation}`);
      const local = page.getByRole('region', { name: 'Local resources', exact: true });
      for (const name of [
        `EDGE, ${endOf(upper)}`,
        `EDGE, ${endOf(lower)}`,
        'EDGE, Upper switch',
        `EDGE, ${endOf(upper)}, ${endOf(marked)}`,
      ])
        await expect(local.getByRole('button', { name, exact: true })).toHaveCount(1);
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`the way adds no identity that the list did not show at ${size.width}px`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
      const phone = size === PHONE;
      const words = currentPlace(page).locator('.place-words');
      const changes = [textField('description', 'Office floor')];
      const write = m.Write.create({ kind: m.AssetKind.L2_DOMAIN, changes });
      const segment: AssetRef = (await rpc({ oneofKind: 'write', write })).mutation.targets[0];
      const list = page.getByRole('region', { name: 'Inventory', exact: true });

      await page.setViewportSize(size);
      await page.goto(`${url}/#/?view=${m.View.NETWORK}&kind=${m.AssetKind.L2_DOMAIN}`);
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      await expect(rowsOf(page)).toHaveCount(1);
      // Only a desktop has a column of identities.
      await expect(list.getByText(endOf(segment))).toHaveCount(phone ? 0 : 1);
      await list.getByRole('button', { name: 'Unnamed resource', exact: true }).click();
      await expect(page).toHaveURL(new RegExp(`asset=${segment.assetId}`));
      await expect(placeName(page)).toHaveText('l2 domain');
      await expect(words).toHaveText(`· ${phone ? 'Office floor' : endOf(segment)}`);
      if (phone)
        await expect(treeEntry(page)).toHaveAccessibleName(
          'l2 domain, Office floor, browse the resource tree',
        );
      // A link has shown nothing before, so there the kind alone would not say which one it is.
      const link = page.url();
      await page.goto('about:blank');
      await page.goto(link);
      await expect(words).toHaveText(`· ${endOf(segment)}`);

      // A name that ends like the label of another resource stays as the row shows it.
      const misleading = await create(m.AssetKind.DEVICE, 'EDGE (0a1b2c3d)');
      await page.goto('about:blank');
      await page.goto(`${url}/#/?search=EDGE`);
      await list.getByRole('button', { name: 'EDGE (0a1b2c3d)', exact: true }).click();
      await expect(placeName(page)).toHaveText('EDGE (0a1b2c3d)');
      if (phone) await expect(words).toHaveCount(0);
      else await expect(words).toHaveText(`· ${endOf(misleading)}`);

      // The heading of a group names the owner without its identity on any screen.
      const rack = await create(m.AssetKind.RACK, 'R07 (0a1b2c3d)');
      await create(m.AssetKind.DEVICE, 'CORE', rack);
      await page.goto('about:blank');
      await page.goto(`${url}/#/?search=CORE`);
      await expect(rowsOf(page)).toHaveCount(1);
      await list.locator('.context-group').getByRole('button').click();
      await expect(page).toHaveURL(new RegExp(`asset=${rack.assetId}`));
      await expect(placeName(page)).toHaveText('R07 (0a1b2c3d)');
      await expect(words).toHaveCount(0);
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`the way keeps the kind that told an owner of a listed row at ${size.width}px`, async ({
    page,
  }) => {
    // The page describes the owners of its rows too, and that is not what the person chose by.
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const phone = size === PHONE;
      const hall = await create(m.AssetKind.LOCATION, 'HALL');
      // The page describes owners of one name only when it lists something in each of them.
      const twin = await create(m.AssetKind.RACK, 'EDGE', hall);
      await create(m.AssetKind.DEVICE, 'EDGE-blade', twin);
      const changes = [textField('name', 'EDGE'), textField('description', 'Upper switch')];
      const write = m.Write.create({ kind: m.AssetKind.DEVICE, parent: hall, changes });
      const device: AssetRef = (await rpc({ oneofKind: 'write', write }, hall)).mutation.targets[0];
      const port = await create(m.AssetKind.PORT, 'EDGE-uplink', device);
      const words = currentPlace(page).locator('.place-words');

      await page.setViewportSize(size);
      await page.goto(`${url}/#/?search=EDGE`);
      await expect(rowsOf(page)).toHaveCount(4);
      await page
        .getByRole('region', { name: 'Inventory', exact: true })
        .getByRole('button', { name: 'EDGE, device', exact: true })
        .click();
      await expect(page).toHaveURL(new RegExp(`asset=${device.assetId}`));
      await expect(words).toHaveText('· device');
      await expect(words).toHaveAttribute('title', 'device · Upper switch');

      // The tree tells the same device by its kind on the way to its port.
      await page.goto('about:blank');
      await page.goto(`${url}/#/?search=EDGE`);
      await expect(rowsOf(page)).toHaveCount(4);
      if (phone) await treeEntry(page).click();
      await expandRow(page, 'HALL');
      await resourceTree(page)
        .getByRole('button', { name: 'Expand EDGE, device', exact: true })
        .click();
      await treeRow(page, 'EDGE-uplink').click();
      await expect(page).toHaveURL(new RegExp(`(asset|branch)=${port.assetId}`));
      await expect(placeName(page)).toHaveText('EDGE-uplink');
      await expect(words).toHaveText('· device');
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`an owner keeps its mark while its twin is not read at ${size.width}px`, async ({
    page,
  }) => {
    // The tree reads a wide level by pages. A twin on a page that is not in memory leaves the
    // owner alone with its name there, which does not mean that nothing else has that name.
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const rack = await create(m.AssetKind.RACK, 'R07');
      for (let i = 0; i < 24; i++)
        await create(m.AssetKind.DEVICE, `a-${String(i).padStart(2, '0')}`, rack);
      const twins = [
        await create(m.AssetKind.DEVICE, 'EDGE', rack),
        await create(m.AssetKind.DEVICE, 'EDGE', rack),
      ];
      // Rows of one name follow the order of their identities, so the first one ends its page.
      const [first] = twins.sort((a, b) => (a.assetId < b.assetId ? -1 : 1));
      const end = first.assetId.slice(-8);
      const port = await create(m.AssetKind.PORT, 'uplink', first);

      const release = Promise.withResolvers<void>();
      await page.route(CALLS, async (route) => {
        const { command } = sentRequest(route);
        const next = command.oneofKind === 'browse' && command.browse.after;
        if (next && command.browse.query?.focus?.assetId === rack.assetId) await release.promise;
        // The page may have abandoned the read meanwhile.
        await route.continue().catch(() => undefined);
      });
      const phone = size === PHONE;
      await page.setViewportSize(size);
      await page.goto(url);
      if (phone) await treeEntry(page).click();
      await (await openFind(page)).fill('EDGE');
      await matches(page)
        .getByRole('treeitem', { name: `EDGE, device, ${end}, R07`, exact: true })
        .click();
      await expect(page).toHaveURL(new RegExp(`branch=${first.assetId}`));
      const words = currentPlace(page).locator('.place-words');
      await expect(words).toHaveText(`· ${end}`);

      if (phone) await treeEntry(page).click();
      await (await openFind(page)).fill('');
      const row = resourceTree(page).getByRole('treeitem', { name: 'EDGE, device', exact: true });
      await row.getByRole('button', { name: 'Expand EDGE', exact: true }).click();
      await treeRow(page, 'uplink').click();
      await expect(page).toHaveURL(new RegExp(`(asset|branch)=${port.assetId}`));
      await expect(placeName(page)).toHaveText('uplink');
      await expect(words).toHaveText(`· ${end}`);
      release.resolve();
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`prefixes that show the same CIDR are told apart at ${size.width}px`, async ({ page }) => {
    // Without a known namespace nothing forbids two records of one CIDR, and a prefix
    // without a name shows its CIDR, which can also be the name of another one.
    await withFieldHost(async (url) => {
      const { m, rpc } = workspaceClient(url);
      const prefix = async (cidr: string, named: { name?: string } = {}) => {
        const kind = m.AssetKind.PREFIX;
        const sharing = m.SharedUse.EXCLUSIVE;
        const network = m.Network.create({ kind, cidr, sharing, ...named });
        return (await rpc({ oneofKind: 'network', network })).mutation.targets[0];
      };
      const unnamed = '192.0.2.0/24';
      const mixed = '198.51.100.0/24';
      const alone = '203.0.113.0/24';
      const twins = [
        { cidr: unnamed, target: await prefix(unnamed), named: false },
        { cidr: unnamed, target: await prefix(unnamed), named: false },
        { cidr: mixed, target: await prefix(mixed), named: false },
        { cidr: mixed, target: await prefix(mixed, { name: mixed }), named: true },
      ];
      const single = await prefix(alone);

      await page.setViewportSize(size);
      await page.goto(`${url}/#/?view=${m.View.NETWORK}`);
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      await expect(rowsOf(page)).toHaveCount(5);
      if (size === PHONE) await page.getByRole('button', { name: 'Select', exact: true }).click();
      const row = ({ assetId }: AssetRef) =>
        page
          .getByRole('region', { name: 'Inventory', exact: true })
          .locator(`[data-resource*="${assetId}"]`);
      for (const { cidr, target, named } of twins) {
        const end = target.assetId.slice(-8);
        const button = row(target).getByRole('button', { name: `${cidr}, ${end}`, exact: true });
        await expect(button).toHaveText(cidr);
        // The identity is spoken once, also where it stands for a missing name.
        await expect(row(target).getByRole('checkbox')).toHaveAccessibleName(
          named ? `Select ${cidr}, ${end}` : `Select ${cidr} (${end})`,
        );
        // On a desktop the column of identities shows it.
        await expect(row(target).getByText(end, { exact: true })).toBeVisible();
      }
      await expect(row(single).getByRole('button', { name: alone, exact: true })).toBeVisible();
      if (size !== PHONE) return;
      await expect(row(single)).not.toContainText(single.assetId.slice(-8));

      // The frame of the keyboard focus does not cover the words that tell the rows apart.
      const { cidr, target } = twins[1];
      const end = target.assetId.slice(-8);
      await row(target).getByRole('checkbox').focus();
      await page.keyboard.press('Space');
      await expect(row(target).getByRole('checkbox')).toBeChecked();
      await page.keyboard.press('Tab');
      const button = row(target).getByRole('button', { name: `${cidr}, ${end}`, exact: true });
      await expect(button).toBeFocused();
      const frameEnd = await button.evaluate((element) => {
        const { outlineStyle, outlineWidth, outlineOffset } = getComputedStyle(element);
        if (outlineStyle !== 'solid') throw Error('The focus is not visible');
        const reach = parseFloat(outlineWidth) + parseFloat(outlineOffset);
        return element.getBoundingClientRect().bottom + Math.max(0, reach);
      });
      const mark = await row(target).getByText(end, { exact: true }).boundingBox();
      expect(frameEnd).toBeLessThanOrEqual(mark!.y);
    });
  });

// The page keeps its scroll when the card takes the place of the list. Its name alone is the same
// for both prefixes, so the mark in the way above it has to be on the screen too.
for (const size of [PHONE, { width: 900, height: 490 }])
  test(`a card opened from a scrolled list shows which twin it is at ${size.width}px`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, rpc } = workspaceClient(url);
      const cidr = '192.0.2.0/24';
      const prefix = async (): Promise<AssetRef> => {
        const kind = m.AssetKind.PREFIX;
        const sharing = m.SharedUse.EXCLUSIVE;
        const network = m.Network.create({ kind, cidr, sharing, name: cidr });
        return (await rpc({ oneofKind: 'network', network })).mutation.targets[0];
      };
      const twins = [await prefix(), await prefix()];
      const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
      const scrollY = () => page.evaluate(() => window.scrollY);
      const row = ({ assetId }: AssetRef) =>
        page
          .getByRole('region', { name: 'Inventory', exact: true })
          .locator(`[data-resource*="${assetId}"]`);

      await page.setViewportSize(size);
      await page.goto(`${url}/#/?search=${encodeURIComponent(cidr)}`);
      await expect(rowsOf(page)).toHaveCount(2);
      if (size === PHONE) await page.getByRole('button', { name: 'Select', exact: true }).click();
      const checked = row(twins[0]).getByRole('checkbox');
      await checked.click();
      await expect(checked).toBeChecked();

      const words = currentPlace(page).locator('.place-words');
      const heading = details(page).getByRole('heading', { name: cidr, exact: true, level: 2 });
      for (const target of twins)
        for (const way of ['tap', 'Enter']) {
          const opener = row(target).getByRole('button', {
            name: `${cidr}, ${endOf(target)}`,
            exact: true,
          });
          await opener.focus();
          // Just far enough for the way to leave the screen: the name of the card stays on it.
          await currentPlace(page).evaluate((element) =>
            window.scrollBy(0, Math.ceil(element.getBoundingClientRect().bottom) + 7),
          );
          await expect(currentPlace(page)).not.toBeInViewport();
          await expect(opener).toBeInViewport({ ratio: 1 });
          const left = await scrollY();
          if (way === 'tap') await opener.click();
          else await page.keyboard.press('Enter');

          await expect(heading).toBeFocused();
          await expect(heading).toBeInViewport({ ratio: 1 });
          await expect(words).toHaveText(`· ${endOf(target)}`);
          await expect(words).toBeInViewport({ ratio: 1 });

          // Reading on is up to the person.
          await page.mouse.move(size.width - 195, 420);
          await page.mouse.wheel(0, 300);
          await expect(words).not.toBeInViewport();
          await page.goBack();
          await expect(details(page)).toHaveCount(0);
          await expect(opener).toBeFocused();
          await expect.poll(scrollY).toBe(left);
          await expect(checked).toBeChecked();
          await expect(row(twins[1]).getByRole('checkbox')).not.toBeChecked();
        }
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`a segment without a name is told apart from one named like that at ${size.width}px`, async ({
    page,
  }) => {
    // The words for a missing name are also a name that a person can give.
    await withFieldHost(async (url) => {
      const { m, rpc } = workspaceClient(url);
      const title = 'Unnamed resource';
      const segment = async (...named: ReturnType<typeof textField>[]) => {
        const changes = [textField('description', 'Office floor'), ...named];
        const write = m.Write.create({ kind: m.AssetKind.L2_DOMAIN, changes });
        return (await rpc({ oneofKind: 'write', write })).mutation.targets[0];
      };
      const row = ({ assetId }: AssetRef) =>
        page
          .getByRole('region', { name: 'Inventory', exact: true })
          .locator(`[data-resource*="${assetId}"]`);
      const open = async (count: number) => {
        await page.goto(`${url}/#/?view=${m.View.NETWORK}&kind=${m.AssetKind.L2_DOMAIN}`);
        await page.reload();
        await page.getByRole('button', { name: 'Table', exact: true }).click();
        await expect(rowsOf(page)).toHaveCount(count);
      };
      const unnamed = await segment();
      await page.setViewportSize(size);
      await open(1);
      await expect(row(unnamed).getByRole('button', { name: title, exact: true })).toBeVisible();
      if (size === PHONE) await expect(row(unnamed)).not.toContainText(unnamed.assetId.slice(-8));

      const named = await segment(textField('name', title));
      await open(2);
      const expectTold = async () => {
        for (const target of [unnamed, named]) {
          const end = target.assetId.slice(-8);
          const button = row(target).getByRole('button', { name: `${title}, ${end}`, exact: true });
          await expect(button).toHaveText(title);
          await expect(row(target).getByText(end, { exact: true })).toBeVisible();
        }
      };
      await expectTold();
      if (size === PHONE) {
        await page.getByRole('button', { name: 'Select', exact: true }).click();
        await expectTold();
      }
      const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
      await expect(row(unnamed).getByRole('checkbox')).toHaveAccessibleName(
        `Select l2 domain (${endOf(unnamed)})`,
      );
      await expect(row(named).getByRole('checkbox')).toHaveAccessibleName(
        `Select ${title}, ${endOf(named)}`,
      );
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`a prefix named like the label of another is chosen apart from it at ${size.width}px`, async ({
    page,
  }) => {
    // The choice of a prefix without a name speaks its identity, and a name can be the same words.
    await withFieldHost(async (url) => {
      const { m, rpc } = workspaceClient(url);
      const prefix = async (cidr: string, named: { name?: string } = {}) => {
        const kind = m.AssetKind.PREFIX;
        const sharing = m.SharedUse.EXCLUSIVE;
        const network = m.Network.create({ kind, cidr, sharing, ...named });
        return (await rpc({ oneofKind: 'network', network })).mutation.targets[0];
      };
      const cidr = '192.0.2.0/24';
      const unnamed = await prefix(cidr);
      const copied = `${cidr} (${unnamed.assetId.slice(-8)})`;
      const named = await prefix('198.51.100.0/24', { name: copied });

      await page.setViewportSize(size);
      await page.goto(`${url}/#/?view=${m.View.NETWORK}&kind=${m.AssetKind.PREFIX}`);
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      await expect(rowsOf(page)).toHaveCount(2);
      if (size === PHONE) await page.getByRole('button', { name: 'Select', exact: true }).click();
      const row = ({ assetId }: AssetRef) =>
        page
          .getByRole('region', { name: 'Inventory', exact: true })
          .locator(`[data-resource*="${assetId}"]`);
      const choiceOf = (target: AssetRef) => row(target).getByRole('checkbox');
      await expect(choiceOf(unnamed)).toHaveAccessibleName(`Select ${copied}`);
      await expect(choiceOf(named)).toHaveAccessibleName(
        `Select ${copied}, ${named.assetId.slice(-8)}`,
      );
      // Their titles differ, so the buttons need nothing more.
      await expect(row(unnamed).getByRole('button', { name: cidr, exact: true })).toBeVisible();
      await expect(row(named).getByRole('button', { name: copied, exact: true })).toBeVisible();

      await choiceOf(named).focus();
      await page.keyboard.press('Space');
      await expect(choiceOf(named)).toBeChecked();
      await expect(choiceOf(unnamed)).not.toBeChecked();
    });
  });

for (const size of [DESKTOP, PHONE])
  test(`the tree tells a prefix from one named like its label at ${size.width}px`, async ({
    page,
  }) => {
    // Prefixes without a name are listed last, so the two are no neighbours.
    await withFieldHost(async (url) => {
      const { m, rpc } = workspaceClient(url);
      const prefix = async (cidr: string, named: { name?: string } = {}) => {
        const kind = m.AssetKind.PREFIX;
        const sharing = m.SharedUse.EXCLUSIVE;
        const network = m.Network.create({ kind, cidr, sharing, ...named });
        return (await rpc({ oneofKind: 'network', network })).mutation.targets[0];
      };
      const endOf = ({ assetId }: AssetRef) => assetId.slice(-8);
      const pair = async (cidr: string, namedCidr: string) => {
        const unnamed = await prefix(cidr);
        const label = `${cidr} (${endOf(unnamed)})`;
        return { label, unnamed, named: await prefix(namedCidr, { name: label }) };
      };
      const other = await pair('192.0.2.0/24', '198.51.100.128/25');
      // Here the CIDR is in the name already and tells nothing.
      const equal = await pair('203.0.113.0/24', '203.0.113.0/24');
      for (const name of ['Backup', 'Guests', 'Office'])
        await prefix(`10.0.${name.length}.0/24`, { name });

      await page.setViewportSize(size);
      const openTree = async () => {
        // A new page each time, so that nothing told before helps the next choice.
        await page.goto('about:blank');
        await page.goto(`${url}/#/?view=${m.View.NETWORK}&networkTable=1`);
        if (size === PHONE) await treeEntry(page).click();
      };
      const cases = [
        { target: other.unnamed, name: other.label, mark: '' },
        { target: other.named, name: other.label, mark: '198.51.100.128/25' },
        { target: equal.unnamed, name: equal.label, mark: '' },
        { target: equal.named, name: equal.label, mark: endOf(equal.named) },
      ];
      for (const { target, name, mark } of cases) {
        await openTree();
        const told = [name, 'prefix', mark].filter(Boolean).join(', ');
        const row = resourceTree(page).getByRole('treeitem', { name: told, exact: true });
        const caption = [name, mark].filter(Boolean).join(' · ');
        const words = row.locator('.ellipsis');
        await expect(words).toHaveText(caption);
        await expect(row).toHaveAttribute('title', caption);
        await expect(
          row.getByRole('button', {
            name: `Expand ${[name, mark].filter(Boolean).join(', ')}`,
            exact: true,
          }),
        ).toBeVisible();

        const tip = page.getByRole('tooltip');
        if (size === DESKTOP && target === other.named) {
          // The pane has no room for the CIDR, which the keyboard has to show before a choice.
          expect(await words.evaluate((it) => it.scrollWidth > it.clientWidth)).toBe(true);
          const before = await row.boundingBox();
          await resourceTree(page).focus();
          await page.keyboard.press('Home');
          const id = await row.getAttribute('id');
          const active = () => resourceTree(page).getAttribute('aria-activedescendant');
          for (let step = 0; step < cases.length + 3 && (await active()) !== id; step++)
            await page.keyboard.press('ArrowDown');
          await expect(resourceTree(page)).toHaveAttribute('aria-activedescendant', id!);
          await expect(tip).toHaveText(caption);
          await expect(tip).toBeInViewport({ ratio: 1 });
          expect(await row.boundingBox()).toEqual(before);
          // The last row has no name, so nothing is left out there.
          await page.keyboard.press('End');
          await expect(resourceTree(page)).not.toHaveAttribute('aria-activedescendant', id!);
          await expect(tip).toHaveCount(0);
        }
        await row.click();
        await expect(tip).toHaveCount(0);
        await expect(page).toHaveURL(new RegExp(`branch=${target.assetId}`));
        // The place itself is named by its identity: no former CIDR stays there.
        const shown = mark ? name : 'prefix';
        await expect(placeName(page)).toHaveText(shown);
        await expect(currentPlace(page).locator('.place-words')).toHaveText(`· ${endOf(target)}`);
        if (size === PHONE)
          await expect(treeEntry(page)).toHaveAccessibleName(
            new RegExp(`${endOf(target)}[^0-9a-f].*browse the resource tree$`, 'i'),
          );
      }
    });
  });

test('services of one name need a mark on a phone only when their addresses do not differ', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'edge-07');
    const installation = await create(m.AssetKind.SOFTWARE_INSTALLATION, 'System', host);
    const services: { name: string; port: number; marked: boolean; target: AssetRef }[] = [];
    for (const [name, port, marked] of [
      ['pair-web', 80, false],
      ['pair-web', 443, false],
      ['pair-same', 8080, true],
      ['pair-same', 8080, true],
      // An address that is not known can still be the same one.
      ['pair-half', 9000, true],
      ['pair-half', 0, true],
      ['pair-quiet', 0, true],
      ['pair-quiet', 0, true],
    ] as const) {
      const target = await create(m.AssetKind.SERVICE, name, installation);
      services.push({ name, port, marked, target });
    }
    const hostNetwork = m.HostNetwork.create({
      installation,
      source: 'Test collection',
      observedAt: 1000n,
      basis: 'test-boot',
      socketCoverage: 'complete',
      routeCoverage: 'not run',
      applicationCoverage: 'not run',
      packetFilterCoverage: 'not run',
      sockets: services
        .filter(({ port }) => port)
        .map(({ port, target }) => ({
          service: target,
          protocol: 'tcp',
          family: 'IPv4',
          bind: '*',
          port,
        })),
    });
    await rpc({ oneofKind: 'hostNetwork', hostNetwork }, installation);

    await page.setViewportSize(PHONE);
    // A search looks below the top level, where the services are.
    await page.goto(`${url}/#/?kind=${m.AssetKind.SERVICE}&search=pair-`);
    await expect(rowsOf(page)).toHaveCount(services.length);
    const row = ({ assetId }: AssetRef) =>
      page
        .getByRole('region', { name: 'Inventory', exact: true })
        .locator(`[data-resource*="${assetId}"]`);
    const expectTold = async () => {
      for (const { name, port, marked, target } of services) {
        const end = target.assetId.slice(-8);
        await expect(row(target)).toContainText(port ? `*:${port}/tcp` : 'Address not known');
        await expect(row(target).getByText(end, { exact: true })).toHaveCount(marked ? 1 : 0);
        // A person who hears the list is told the exact service in any case.
        await expect(
          row(target).getByRole('button', { name: `${name}, ${end}`, exact: true }),
        ).toBeVisible();
      }
    };
    await expectTold();
    await page.getByRole('button', { name: 'Select', exact: true }).click();
    await expectTold();

    const [first, second] = services.map(({ target }) => target) as [AssetRef, AssetRef];
    const choice = row(second).getByRole('checkbox');
    await expect(choice).toHaveAccessibleName(`Select pair-web, ${second.assetId.slice(-8)}`);
    await choice.focus();
    await page.keyboard.press('Space');
    await expect(choice).toBeChecked();
    await expect(row(first).getByRole('checkbox')).not.toBeChecked();
    await page.keyboard.press('Tab');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(new RegExp(`asset=${second.assetId}`));
  });
});

test('equal ports inside a rack name their hosts in sight on a phone', async ({ page }) => {
  // Inside a place the rows have no headings of their owners.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const ports: Record<string, AssetRef> = {};
    for (const host of ['edge-07', 'edge-08']) {
      const device = await create(m.AssetKind.DEVICE, host, rack);
      ports[host] = await create(m.AssetKind.PORT, 'Gi1/0/24', device);
    }
    await page.setViewportSize(PHONE);
    const inside = `branch=${rack.assetId}&branchInc=${rack.incarnation}`;
    await page.goto(`${url}/#/?view=${m.View.NETWORK}&${inside}`);
    await expect(placeName(page)).toHaveText('R07');
    await page.getByRole('button', { name: 'Table', exact: true }).click();
    await expect(rowsOf(page)).toHaveCount(2);
    for (const [host, { assetId }] of Object.entries(ports)) {
      const row = page
        .getByRole('region', { name: 'Inventory', exact: true })
        .locator(`[data-resource*="${assetId}"]`);
      await expect(row.getByText(host)).toBeVisible();
      await expect(row).not.toContainText(assetId.slice(-8));
    }
  });
});

test('another page of the list starts at its first row', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    for (let i = 0; i < 30; i++)
      await create(m.AssetKind.DEVICE, `Server ${String(i).padStart(2, '0')}`);
    await page.setViewportSize(DESKTOP);
    await page.goto(url);
    await page.getByRole('button', { name: 'Next page →', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Server 25', exact: true })).toBeInViewport();
    await expect(page.locator('.inventory-results')).toBeFocused();
  });
});

test('an empty rack offers its own card and a way out of the scope', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const site = await create(m.AssetKind.SITE, 'Main site');
    const rack = await create(m.AssetKind.RACK, 'R07', site);
    await page.setViewportSize(DESKTOP);
    await page.goto(`${url}/#/?scope=${rack.assetId}&scopeInc=${rack.incarnation}`);
    const place = currentPlace(page);
    await expect(place).toContainText('Main site');
    await expect(place.locator('[aria-current]')).toHaveText('R07');
    await page.getByRole('button', { name: 'Open the card of R07', exact: true }).click();
    await expect(details(page).getByRole('heading', { name: 'R07', exact: true })).toBeVisible();
    await page.goBack();
    await page.getByRole('button', { name: 'Clear the selected scope', exact: true }).click();
    await expect(place.locator('[aria-current]')).toHaveText('All permitted infrastructure');
  });
});
