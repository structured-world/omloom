import { expect, type Page } from '@playwright/test';
import type { AssetRef } from './messages.ts';
import { sentRequest } from './workspace-client.ts';

export const CALLS = '**/omloom.workspace.v1.Workspace/Call';

/** Holds the reads of one place until released: those of the tree, of the list or of its card. */
export async function holdReads(page: Page, reader: 'browse' | 'query' | 'read', focus: AssetRef) {
  const arrived = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const held = async (route: Parameters<Parameters<Page['route']>[1]>[0]) => {
    const { command } = sentRequest(route);
    const place =
      command.oneofKind === 'browse'
        ? command.browse.query?.focus
        : command.oneofKind === 'query'
          ? command.query.focus
          : command.oneofKind === 'read'
            ? command.read.target
            : undefined;
    if (command.oneofKind === reader && place?.assetId === focus.assetId) {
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

/** The search of the tree, which is there only once it has been asked for. */
export const findField = (page: Page) =>
  page.getByRole('textbox', { name: 'Find in tree', exact: true });

/** The field of that search, opened by the action of the tree unless it is open already. */
export async function openFind(page: Page) {
  const action = page.getByRole('button', { name: 'Find in tree', exact: true });
  if ((await action.getAttribute('aria-expanded')) === 'false') await action.click();
  const field = findField(page);
  await expect(field).toBeVisible();
  return field;
}

/** Where the page says it is. */
export const currentPlace = (page: Page) =>
  page.getByRole('navigation', { name: 'Current place', exact: true });

/** The name of the place itself, which on a phone is part of a button with an icon. */
export const placeName = (page: Page) => currentPlace(page).locator('strong');

/** What opens the tree on a phone: the current place, or a button of its own without one. */
export const treeEntry = (page: Page) =>
  page.getByRole('button', { name: /browse the resource tree$/i });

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
