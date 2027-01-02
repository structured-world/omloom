import { test, expect, type Locator, type Page } from '@playwright/test';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { estate } from './estate.ts';
import { withFieldHost } from './field-host.ts';
import {
  CALLS,
  currentPlace,
  details,
  findField,
  openFind,
  placeName,
  rowsOf,
  treeRow,
} from './navigation.ts';
import { sentRequest, workspaceClient } from './workspace-client.ts';

const LAPTOP = { width: 1280, height: 720 };
const PHONE = { width: 390, height: 844 };
const OUTSIDE = 'Outside the scope';

const searchField = (page: Page) =>
  page.getByRole('textbox', { name: 'Search all records', exact: true });
const searchButton = (page: Page) =>
  page.getByRole('button', { name: 'Search all records', exact: true });
const results = (page: Page) =>
  page.getByRole('tree', { name: 'Found in all records', exact: true });
const found = (page: Page) => results(page).getByRole('treeitem');
/** The result that says all of this before it is opened. */
const result = (page: Page, ...words: string[]) =>
  words.reduce((rows, text) => rows.filter({ hasText: text }), found(page));
const heading = (page: Page, name: string) =>
  details(page).getByRole('heading', { name, exact: true, level: 2 });

/** Searches from the header, or from its own screen on a phone. */
async function searchFor(page: Page, term: string) {
  const field = searchField(page);
  if (page.viewportSize()!.width === PHONE.width && !(await field.isVisible()))
    await searchButton(page).click();
  // The same term again is no change, but the click shows its results.
  else await field.click();
  await field.fill(term);
}

/** The terms that the header has asked the server for, an empty one included. */
function watchSearches(page: Page) {
  const terms: string[] = [];
  page.on('request', (request) => {
    if (!request.url().endsWith('.Workspace/Call')) return;
    const { command } = sentRequest(request);
    const query = command.oneofKind === 'browse' ? command.browse.query : undefined;
    // The trees beside the list ask for no addresses, so this tells their reads apart.
    if (query?.columns.includes('cidr')) terms.push(query.search);
  });
  return terms;
}

type Command = ReturnType<typeof sentRequest>['command'];
const searches = (term: string) => (command: Command) =>
  command.oneofKind === 'browse' && command.browse.query?.search === term;

/** Holds the matching calls. Their release ends once the page has dealt with each answer. */
async function holdCalls(page: Page, matches: (command: Command) => boolean) {
  const arrived = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const ended: Promise<void>[] = [];
  await page.route(CALLS, async (route) => {
    if (matches(sentRequest(route).command)) {
      const held = route.request();
      const end = Promise.withResolvers<void>();
      // The page can also give the call up, even before its release.
      for (const event of ['requestfinished', 'requestfailed'] as const)
        page.on(event as 'requestfinished', (request) => {
          if (request === held) end.resolve();
        });
      ended.push(end.promise);
      arrived.resolve();
      await release.promise;
    }
    await route.continue().catch(() => undefined);
  });
  return {
    arrived: arrived.promise,
    async release() {
      release.resolve();
      await page.unrouteAll({ behavior: 'wait' });
      await Promise.all(ended);
      // What the page does with an answer is on the screen after the next frame.
      await page.evaluate(
        () =>
          new Promise<void>((done) =>
            requestAnimationFrame(() => requestAnimationFrame(() => done())),
          ),
      );
    },
  };
}

test('icons keep their width on a phone before their font arrives', async ({ page }) => {
  // Until then an icon is the word that names it, wide enough to scroll the page sideways.
  await page.route('**/*.woff2', (route) => route.abort());
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    await create(m.AssetKind.RACK, 'R07');
    await page.setViewportSize(PHONE);
    await page.goto(url);
    await expect(searchButton(page)).toBeVisible();
    await expect(rowsOf(page)).toHaveCount(1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(PHONE.width);
  });
});

/** Presses a key that belongs to the word being composed, and tells whether the page took it. */
const takesComposingKey = (field: Locator, key: string) =>
  field.evaluate(
    (element, pressed) =>
      !element.dispatchEvent(
        new KeyboardEvent('keydown', {
          key: pressed,
          code: pressed,
          isComposing: true,
          bubbles: true,
          cancelable: true,
        }),
      ),
    key,
  );

for (const size of [LAPTOP, PHONE])
  test(`records of every kind are told apart before opening at ${size.width}px`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, system } = await estate(url);
      await page.setViewportSize(size);
      await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
      await expect(rowsOf(page)).toHaveCount(1);

      await searchFor(page, 'vm-api');
      await expect(found(page)).toHaveCount(3);
      await expect(result(page, 'virtual machine', 'esx-01 / esxi-01')).toHaveCount(1);
      await expect(result(page, 'software installation', 'esxi-01 / vm-api')).toHaveCount(1);
      await expect(result(page, 'ip address · Production · 198.51.100.21/24')).toHaveCount(1);
      // Everything is in reach when no scope has been chosen.
      await expect(results(page).getByText(OUTSIDE)).toHaveCount(0);

      await searchFor(page, 'Applications');
      await expect(found(page)).toHaveCount(2);
      await expect(result(page, 'l2 domain')).toHaveCount(1);
      await expect(result(page, 'prefix · Production · 198.51.100.0/24')).toHaveCount(1);

      await searchFor(page, '198.51.100.21');
      await expect(result(page, 'vm-api', '198.51.100.21/24', 'Production')).toHaveCount(1);
      await expect(result(page, 'bench', '198.51.100.21/24', 'Laboratory')).toHaveCount(1);
      await expect(results(page).getByText('Place not known')).toHaveCount(0);

      // Nothing is known about this address, so nothing is suggested.
      await searchFor(page, '203.0.113.77');
      await expect(found(page)).toHaveCount(1);
      await expect(found(page)).toContainText('address reference · Address space not known');

      await searchFor(page, 'vm-api');
      await result(page, 'software installation').click();
      await expect(heading(page, 'vm-api')).toBeVisible();
      await expect(page).toHaveURL(new RegExp(`asset=${system.assetId}`));
    });
  });

// The space alone tells these two apart, so a long address must not take its room.
test('equal long addresses show their spaces on a phone', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, numbered, spaces } = await estate(url);
    const cidr = '2001:db8:1234:5678:9abc:def0:1234:5678/128';
    for (const space of Object.values(spaces))
      await numbered(m.AssetKind.IP_ADDRESS, 'gateway', cidr, space);
    await page.setViewportSize(PHONE);
    await page.goto(url);
    await searchFor(page, 'gateway');
    await expect(found(page)).toHaveCount(2);
    for (const space of ['Production', 'Laboratory']) {
      const beyond = await result(page, space)
        .locator('.resource-row-place')
        .evaluate((place, name) => {
          const text = document.createTreeWalker(place, NodeFilter.SHOW_TEXT).nextNode()!;
          const range = document.createRange();
          range.setStart(text, text.textContent!.indexOf(name));
          range.setEnd(text, text.textContent!.indexOf(name) + name.length);
          return range.getBoundingClientRect().right - place.getBoundingClientRect().right;
        }, space);
      expect(beyond).toBeLessThanOrEqual(0);
    }
  });
});

// The field must not push the other parts of the header onto further lines.
test('the header keeps one line at every width with the field in it', async ({ page }) => {
  await withFieldHost(async (url) => {
    await page.setViewportSize(LAPTOP);
    await page.goto(url);
    const header = page.getByRole('banner');
    const height = async () => (await header.boundingBox())?.height;
    await expect(searchField(page)).toBeVisible();
    const line = await height();
    for (const width of [1101, 1100, 960, 760, 701]) {
      await page.setViewportSize({ width, height: 720 });
      await expect.poll(height).toBe(line);
      await expect(searchField(page)).toBeInViewport({ ratio: 1 });
      const refresh = header.getByRole('button', { name: 'Refresh', exact: true });
      await expect(refresh).toBeInViewport({ ratio: 1 });
    }
  });
});

test('spaces alone ask for nothing and open nothing', async ({ page }) => {
  await withFieldHost(async (url) => {
    await estate(url);
    await page.setViewportSize(LAPTOP);
    await page.goto(url);
    await expect(rowsOf(page).first()).toBeVisible();
    const terms = watchSearches(page);
    const field = searchField(page);
    await field.click();
    await page.keyboard.press('Enter');
    await page.keyboard.type('   ');
    await page.keyboard.press('Enter');
    await expect(field).toBeFocused();
    await expect(results(page)).toHaveCount(0);

    // To the server this is a space as well, though not to every function of the browser.
    await field.fill('\u0085');
    await page.keyboard.press('Enter');
    await expect(field).toBeFocused();
    await expect(results(page)).toHaveCount(0);

    await field.fill('\u0085 esx-01 ');
    await expect(found(page)).toHaveCount(1);
    await field.fill('');
    await expect(results(page)).toHaveCount(0);
    expect(terms).toEqual(['esx-01']);
  });
});

test('leaving the search without a choice changes neither scope nor selection', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rack, create } = await estate(url);
    await create(m.AssetKind.DEVICE, 'esx-02', rack);
    await page.setViewportSize(LAPTOP);
    await page.goto(
      `${url}/#/?view=${m.View.HARDWARE}&scope=${rack.assetId}&scopeInc=${rack.incarnation}`,
    );
    await expect(rowsOf(page).first()).toBeVisible();
    const mark = rowsOf(page).first().getByRole('checkbox');
    await mark.click();
    const address = page.url();
    const steps = await page.evaluate(() => history.length);

    const field = searchField(page);
    await field.fill('vm-api');
    await expect(found(page)).toHaveCount(3);
    await page.keyboard.press('ArrowDown');
    await expect(results(page)).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Escape');
    await expect(results(page)).toHaveCount(0);
    await expect(field).toBeFocused();
    await expect(field).toHaveValue('vm-api');

    // The keyboard brings the same results back.
    await page.keyboard.press('ArrowDown');
    await expect(results(page)).toBeFocused();
    await page.getByRole('heading', { level: 1 }).click();
    await expect(results(page)).toHaveCount(0);
    await expect(mark).toBeChecked();
    expect(page.url()).toBe(address);
    expect(await page.evaluate(() => history.length)).toBe(steps);
  });
});

for (const size of [LAPTOP, PHONE])
  test(`a result outside the scope says so, and Back restores the scope at ${size.width}px`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, rack, create, address } = await estate(url);
      for (let at = 1; at <= 24; at++)
        await create(m.AssetKind.DEVICE, `host-${String(at).padStart(2, '0')}`, rack);
      await page.setViewportSize(size);
      await page.goto(
        `${url}/#/?view=${m.View.HARDWARE}&scope=${rack.assetId}&scopeInc=${rack.incarnation}`,
      );
      await expect(rowsOf(page)).toHaveCount(25);
      const scrollY = () => page.evaluate(() => window.scrollY);
      const list = page.url();
      const opener = size === PHONE ? searchButton(page) : searchField(page);

      await searchFor(page, 'vm-api');
      // The machine runs on a host of the rack, its address belongs to no place there.
      await expect(result(page, 'virtual machine').getByText(OUTSIDE)).toHaveCount(0);
      await expect(result(page, 'ip address').getByText(OUTSIDE)).toBeVisible();
      await expect(result(page, 'ip address')).toHaveAccessibleName(new RegExp(`${OUTSIDE}$`));
      await result(page, 'ip address').click();
      await expect(heading(page, 'vm-api')).toBeVisible();
      await expect(results(page)).toHaveCount(0);
      await expect(page).toHaveURL(new RegExp(`asset=${address.assetId}`));
      await expect(page).not.toHaveURL(/[?&]scope=/);
      await expect(currentPlace(page).getByText(OUTSIDE)).toBeVisible();

      await page.goBack();
      await expect(details(page)).toHaveCount(0);
      expect(page.url()).toBe(list);
      await expect(rowsOf(page)).toHaveCount(25);
      await expect(opener).toBeFocused();
      await expect(results(page)).toHaveCount(0);
      expect(await scrollY()).toBe(0);

      // The card itself offers the same way back.
      await searchFor(page, 'vm-api');
      await result(page, 'ip address').click();
      await page.getByRole('button', { name: 'Return to the scope', exact: true }).click();
      await expect(details(page)).toHaveCount(0);
      expect(page.url()).toBe(list);
      await expect(currentPlace(page).getByText(OUTSIDE)).toHaveCount(0);

      // Inside the scope the scope stays.
      await searchFor(page, 'esx-01');
      await result(page, 'device · R07').click();
      await expect(heading(page, 'esx-01')).toBeVisible();
      await expect(page).toHaveURL(/[?&]scope=/);
      await expect(currentPlace(page).getByText(OUTSIDE)).toHaveCount(0);
    });
  });

// A phone shows an open card without the header, so there this way does not exist.
test('Back to an open card returns to the search that led away from it', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rack } = await estate(url);
    await page.setViewportSize(LAPTOP);
    await page.goto(
      `${url}/#/?view=${m.View.HARDWARE}&asset=${rack.assetId}&incarnation=${rack.incarnation}`,
    );
    await expect(heading(page, 'R07')).toBeFocused();
    const card = page.url();
    await searchFor(page, 'Applications');
    await result(page, 'prefix').click();
    await expect(heading(page, 'Applications')).toBeFocused();
    await page.goBack();
    await expect(heading(page, 'R07')).toBeVisible();
    await expect(searchField(page)).toBeFocused();
    expect(page.url()).toBe(card);

    // Forward goes the same way again, which began in the search.
    await page.goForward();
    await expect(heading(page, 'Applications')).toBeFocused();
    await page.goBack();
    await expect(searchField(page)).toBeFocused();
  });
});

// The mark belongs to one way to a card. Reached again when there is no scope any more, the same
// card is not outside of anything, and there is no scope to return to.
test('a card found again without a scope is not called outside', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rack } = await estate(url);
    await page.setViewportSize(LAPTOP);
    await page.goto(
      `${url}/#/?view=${m.View.HARDWARE}&scope=${rack.assetId}&scopeInc=${rack.incarnation}`,
    );
    await expect(placeName(page)).toHaveText('R07');
    await searchFor(page, 'Applications');
    await result(page, 'prefix').click();
    await expect(currentPlace(page).getByText(OUTSIDE)).toBeVisible();

    await searchFor(page, 'esx-01');
    await result(page, 'device · R07').click();
    await expect(heading(page, 'esx-01')).toBeVisible();
    await searchFor(page, 'Applications');
    await result(page, 'prefix').click();
    await expect(heading(page, 'Applications')).toBeVisible();
    await expect(currentPlace(page).getByText(OUTSIDE)).toHaveCount(0);

    // Back still leads through the cards to the one that was opened from the scope.
    await page.goBack();
    await expect(heading(page, 'esx-01')).toBeVisible();
    await page.goBack();
    await expect(currentPlace(page).getByText(OUTSIDE)).toBeVisible();
  });
});

// The field passes on what has been typed only after a pause. A search that was left during
// that pause must not come back by itself, and what was typed must not be lost.
test('leaving the search right after typing keeps it closed', async ({ page }) => {
  await withFieldHost(async (url) => {
    await estate(url);
    await page.clock.install();
    await page.setViewportSize(LAPTOP);
    await page.goto(url);
    const field = searchField(page);
    await field.fill('esx-01');
    await expect(found(page)).toHaveCount(1);
    const terms = watchSearches(page);
    await field.fill('vm-api');
    await page.keyboard.press('Escape');
    await expect(results(page)).toHaveCount(0);
    await page.clock.runFor(1_000);
    await expect(results(page)).toHaveCount(0);
    await expect(field).toHaveValue('vm-api');
    expect(terms).toEqual([]);

    await page.keyboard.press('ArrowDown');
    await expect(found(page)).toHaveCount(3);
  });
});

test('a card reached from one outside the scope is not called outside itself', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rack } = await estate(url);
    await page.setViewportSize(LAPTOP);
    await page.goto(
      `${url}/#/?view=${m.View.HARDWARE}&scope=${rack.assetId}&scopeInc=${rack.incarnation}`,
    );
    await expect(placeName(page)).toHaveText('R07');
    await searchFor(page, 'Applications');
    await result(page, 'prefix').click();
    await expect(currentPlace(page).getByText(OUTSIDE)).toBeVisible();
    // The tree now shows everything, so a choice there is a place of its own.
    await treeRow(page, 'R07').click();
    await expect(placeName(page)).toHaveText('R07');
    await expect(currentPlace(page).getByText(OUTSIDE)).toHaveCount(0);
  });
});

test('later matches are read as they come into sight', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    for (let at = 1; at <= 60; at++)
      await create(m.AssetKind.DEVICE, `edge-${String(at).padStart(2, '0')}`);
    await page.setViewportSize(LAPTOP);
    await page.goto(url);
    const terms = watchSearches(page);
    await searchFor(page, 'edge');
    await expect(result(page, 'edge-01')).toBeVisible();
    expect(terms).toHaveLength(1);
    await results(page).focus();
    await expect(async () => {
      await page.keyboard.press('PageDown');
      await expect(result(page, 'edge-60')).toBeVisible({ timeout: 100 });
    }).toPass({ intervals: [10] });
    expect(terms.length).toBeGreaterThan(1);
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await expect(heading(page, 'edge-60')).toBeVisible();
  });
});

test('a late answer brings back neither the former term nor a closed search', async ({ page }) => {
  await withFieldHost(async (url) => {
    await estate(url);
    await page.setViewportSize(LAPTOP);
    await page.goto(url);
    const field = searchField(page);
    const former = await holdCalls(page, searches('esx-01'));
    await field.fill('esx-01');
    await former.arrived;
    await field.fill('Applications');
    await expect(found(page)).toHaveCount(2);
    await former.release();
    await expect(found(page)).toHaveCount(2);
    await expect(result(page, 'Applications')).toHaveCount(2);

    const closed = await holdCalls(page, searches('esx-01'));
    await field.fill('esx-01');
    await closed.arrived;
    await page.keyboard.press('Escape');
    const address = page.url();
    await closed.release();
    await expect(results(page)).toHaveCount(0);
    await expect(field).toBeFocused();
    expect(page.url()).toBe(address);
  });
});

for (const size of [LAPTOP, PHONE])
  test(`Back before the found card has loaded keeps it closed at ${size.width}px`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, rack, address } = await estate(url);
      const opener = size === PHONE ? searchButton(page) : searchField(page);
      await page.setViewportSize(size);
      await page.goto(
        `${url}/#/?view=${m.View.HARDWARE}&scope=${rack.assetId}&scopeInc=${rack.incarnation}`,
      );
      await expect(rowsOf(page)).toHaveCount(1);
      const list = page.url();
      const card = await holdCalls(
        page,
        (command) =>
          command.oneofKind === 'read' && command.read.target?.assetId === address.assetId,
      );
      await searchFor(page, 'vm-api');
      await result(page, 'ip address').click();
      await card.arrived;
      await page.goBack();
      await expect(rowsOf(page)).toHaveCount(1);
      await expect(opener).toBeFocused();
      await card.release();
      await expect(details(page)).toHaveCount(0);
      await expect(opener).toBeFocused();
      expect(page.url()).toBe(list);
    });
  });

// Enter, the arrows and Escape choose among the candidates of an input method. Taken by the
// page, they would search for an unfinished word and lead away from it, or drop it.
test('a word being composed in the tree keeps its keys', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m } = await estate(url);
    await page.setViewportSize(LAPTOP);
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    const field = await openFind(page);
    await field.fill('esx');
    for (const key of ['ArrowDown', 'Escape'])
      expect(await takesComposingKey(field, key)).toBe(false);
    await expect(field).toBeFocused();
    await expect(field).toHaveValue('esx');
    await page.keyboard.press('Escape');
    await expect(field).toHaveCount(0);
  });
});

for (const size of [LAPTOP, PHONE])
  test(`a word being composed keeps its keys at ${size.width}px`, async ({ page }) => {
    await withFieldHost(async (url) => {
      await estate(url);
      await page.setViewportSize(size);
      await page.goto(url);
      await searchFor(page, 'vm-api');
      await expect(found(page)).toHaveCount(3);
      for (const key of ['Enter', 'ArrowDown'])
        expect(await takesComposingKey(searchField(page), key)).toBe(false);
      await expect(searchField(page)).toBeFocused();
      await page.keyboard.press('ArrowDown');
      await expect(results(page)).toBeFocused();
    });
  });

test('access that ends takes the results away', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = await estate(url);
    await page.setViewportSize(LAPTOP);
    await page.goto(url);
    await searchFor(page, 'vm-api');
    await expect(found(page)).toHaveCount(3);
    await page.route(CALLS, (route) =>
      sentRequest(route).command.oneofKind === 'browse'
        ? route.fulfill({
            headers: {
              'content-type': 'application/grpc-web+proto',
              'grpc-status': '7',
              'grpc-message': 'denied',
            },
          })
        : route.continue(),
    );
    // Any change makes the open results read again.
    await create(m.AssetKind.DEVICE, 'another');
    await expect(found(page)).toHaveCount(0);
    await expect(results(page).getByRole('alert')).toBeVisible();
    await expect(results(page)).not.toContainText('esxi-01');
  });
});

test('what may not be read is neither found nor hinted at', async ({ page }) => {
  const dir = await mkdtemp(join(tmpdir(), 'omloom-hidden-search-'));
  try {
    const kept = join(dir, 'data');
    const { m, host } = await withFieldHost(estate, { kept });
    const grants = join(dir, 'grants.json');
    const kinds = ['DEVICE', 'VIRTUAL_MACHINE', 'IP_ADDRESS'].map((kind) => `ASSET_KIND_${kind}`);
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
        await page.setViewportSize(LAPTOP);
        await page.goto(
          `${url}/#/?view=${m.View.HARDWARE}&scope=${host.assetId}&scopeInc=${host.incarnation}`,
        );
        await searchFor(page, 'vm-api');
        await expect(found(page)).toHaveCount(2);
        await expect(result(page, 'virtual machine')).toContainText('Place not known');
        await expect(result(page, 'ip address')).toContainText('Address space not known');
        // The way to its host leads through an installation that may not be read.
        await expect(result(page, 'virtual machine').getByText(OUTSIDE)).toBeVisible();
        for (const hidden of ['esxi-01', 'Production', 'software installation'])
          await expect(results(page)).not.toContainText(hidden);
        for (const term of ['R07', 'Applications', 'esxi-01', 'Production']) {
          await searchFor(page, term);
          await expect(results(page)).toContainText('No resources found.');
        }
      },
      { kept, command: ['target/debug/omloom-dev', '--grants', grants] },
    );
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('the search of the tree opens on request and keeps to its section', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m } = await estate(url);
    await page.setViewportSize(LAPTOP);
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    await expect(treeRow(page, 'R07')).toBeVisible();
    await expect(findField(page)).toHaveCount(0);
    const action = page.getByRole('button', { name: 'Find in tree', exact: true });
    const inTree = page.getByRole('tree', { name: 'Resources found in the tree', exact: true });

    const field = await openFind(page);
    await expect(field).toBeFocused();
    const address = page.url();
    await field.fill('vm-api');
    await expect(inTree).toContainText('No resources found.');
    await searchFor(page, 'vm-api');
    await expect(found(page)).toHaveCount(3);
    await expect(field).toHaveValue('vm-api');

    await field.fill('esx-01');
    await expect(inTree.getByRole('treeitem')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(findField(page)).toHaveCount(0);
    await expect(action).toBeFocused();
    await expect(treeRow(page, 'R07')).toBeVisible();
    await expect(inTree).toHaveCount(0);

    // What was typed last must not start a search that has just been ended.
    await action.click();
    await page.keyboard.type('esx-01');
    await action.click();
    await expect(findField(page)).toHaveCount(0);
    await expect(treeRow(page, 'R07')).toBeVisible();
    await expect(inTree).toHaveCount(0);
    expect(page.url()).toBe(address);
  });
});

test('on a phone the search is a screen that Back leaves without a trace', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rack } = await estate(url);
    await page.setViewportSize(PHONE);
    await page.goto(`${url}/#/?branch=${rack.assetId}&branchInc=${rack.incarnation}`);
    await page.goto(`${url}/#/?view=${m.View.HARDWARE}`);
    await expect(rowsOf(page)).toHaveCount(1);
    const address = page.url();
    await searchButton(page).click();
    await expect(searchField(page)).toBeFocused();
    await searchField(page).fill('vm-api');
    await expect(found(page)).toHaveCount(3);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
    await page.goBack();
    await expect(searchField(page)).toHaveCount(0);
    await expect(page).toHaveURL(address);
    await expect(searchButton(page)).toBeFocused();

    // The term is still there, and so are its results.
    await searchButton(page).click();
    await expect(searchField(page)).toHaveValue('vm-api');
    await expect(found(page)).toHaveCount(3);
    await page.getByRole('dialog').getByRole('button', { name: 'Back', exact: true }).click();
    await expect(searchButton(page)).toBeFocused();
    expect(page.url()).toBe(address);
  });
});
