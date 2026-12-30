import { expect, type Page } from '@playwright/test';
import type { AssetRef } from './messages.ts';
import { sentRequest } from './workspace-client.ts';

export const CALLS = '**/omloom.workspace.v1.Workspace/Call';

/** Holds the reads of one place until released: those of the tree, or those of the list. */
export async function holdReads(page: Page, reader: 'browse' | 'query', focus: AssetRef) {
  const arrived = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const held = async (route: Parameters<Parameters<Page['route']>[1]>[0]) => {
    const { command } = sentRequest(route);
    const query =
      command.oneofKind === 'browse'
        ? command.browse.query
        : command.oneofKind === 'query'
          ? command.query
          : undefined;
    if (command.oneofKind === reader && query?.focus?.assetId === focus.assetId) {
      arrived.resolve();
      await release.promise;
    }
    // The page may have abandoned the read meanwhile.
    await route.continue().catch(() => undefined);
  };
  await page.route(CALLS, held);
  return { arrived: arrived.promise, release: release.resolve };
}

/** The rows of the list, whether or not they are on the screen. */
export const rowsOf = (page: Page) =>
  page.getByRole('region', { name: 'Inventory', exact: true }).locator('[data-resource]');

export const details = (page: Page) =>
  page.getByRole('region', { name: 'Resource details', exact: true });

/**
 * Opens or closes a section and waits until it has slid to its place: until then its
 * contents move, also from under a click that has begun.
 */
export async function toggleSection(page: Page, title: string) {
  await page.getByText(title, { exact: true }).click();
  await page.evaluate(async () => {
    const ending = document
      .getAnimations()
      .filter(({ effect }) => Number.isFinite(Number(effect?.getComputedTiming().endTime)));
    await Promise.allSettled(ending.map(({ finished }) => finished));
  });
}

/** The resource tree: beside the page, or on its own screen on a phone. */
export const resourceTree = (page: Page) =>
  page.getByRole('tree', { name: 'Resource tree', exact: true });

/** Where the page says it is. */
export const currentPlace = (page: Page) =>
  page.getByRole('navigation', { name: 'Current place', exact: true });

/** A row of the tree by the start of what it says: its name, then its kind and distinction. */
export function treeRow(page: Page, name: string, tree = resourceTree(page)) {
  const start = name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return tree.getByRole('treeitem', { name: new RegExp(`^${start}(,|$)`) });
}

export async function expandRow(page: Page, name: string) {
  const row = treeRow(page, name);
  await row.getByRole('button', { name: /^Expand / }).click();
  await expect(row).toHaveAttribute('aria-expanded', 'true');
}

/** The menu of saved views, which names the open one. */
export const savedViews = (page: Page) => page.getByRole('button', { name: /^Saved views?(:|$)/ });

/** Opens a saved view from its menu, where a mark before the name tells whether it is shared. */
export async function openSavedView(page: Page, name: string, mark = '◦') {
  await savedViews(page).click();
  await page.getByRole('button', { name: `${mark} ${name}`, exact: true }).click();
}

/** Waits until the page has read its saved views, so that a test can hold the next read. */
export async function savedViewRead(page: Page, name: string) {
  await savedViews(page).click();
  const entry = page.getByRole('button', { name: `◦ ${name}`, exact: true });
  await expect(entry).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(entry).toHaveCount(0);
}
