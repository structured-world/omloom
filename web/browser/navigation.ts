import { expect, type Page } from '@playwright/test';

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
