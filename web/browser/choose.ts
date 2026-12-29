import { expect, type Locator } from '@playwright/test';

/**
 * Waits for the motion that a person would wait out before reaching for a field.
 * A closing menu or an appearing dialog holds focus requests back, and a field
 * opened meanwhile takes the focus later, from whatever is being filled by then.
 * An unfolding section carries the field and its list off the screen.
 */
async function settled(field: Locator) {
  await expect(field.page().locator('[id^="q-portal--menu"]')).toHaveCount(0);
  await field.evaluate(() => Promise.allSettled(document.getAnimations()
    .filter(({ effect }) => effect instanceof KeyframeEffect
      && (effect.target?.parentElement?.matches('.q-dialog__inner, .q-dialog') || effect.getKeyframes().some(frame => 'height' in frame)))
    .map(animation => animation.finished)));
}

/** Opens a selection field and returns the list of its options. */
export async function openOptions(field: Locator): Promise<Locator> {
  await settled(field);
  // The named element only holds the focus; a person clicks the field around it.
  await field.locator('xpath=ancestor::label[1]').click();
  // The list exists only while it is open; the field names it then.
  await expect(field).toHaveAttribute('aria-controls', /./);
  const id = await field.getAttribute('aria-controls');
  return field.page().locator(`[id="${id}"]`);
}

/** Reads the whole list of a selection field, which renders only the options near its visible part. */
export async function optionTexts(field: Locator): Promise<string[]> {
  const options = (await openOptions(field)).getByRole('option');
  const texts = new Map<number, string>();
  let total: number;
  do {
    const read = await options.evaluateAll(elements => elements.map(element => ({
      position: Number(element.getAttribute('aria-posinset')), total: Number(element.getAttribute('aria-setsize')), text: element.textContent ?? ''
    })));
    for (const { position, text } of read) texts.set(position, text);
    total = read[0]?.total ?? 0;
    if (texts.size < total) await options.last().scrollIntoViewIfNeeded();
  } while (texts.size < total);
  await field.locator('xpath=ancestor::label[1]').click();
  await expect(field).toHaveAttribute('aria-expanded', 'false');
  return [...texts].sort(([left], [right]) => left - right).map(([, text]) => text);
}

/** Types into a search field once it has stopped moving, so that its list opens beside it. */
export async function search(field: Locator, text: string) {
  await settled(field);
  await field.fill(text);
}

/** Chooses an option by the text a person reads. */
export async function choose(field: Locator, option: string | RegExp) {
  await expect(field).toBeEnabled();
  if (await field.evaluate(element => element instanceof HTMLSelectElement)) {
    const text = await field.locator('option').filter({ hasText: option }).first().textContent();
    await field.selectOption({ label: typeof option === 'string' ? option : text ?? '' });
    return;
  }
  const options = await openOptions(field);
  await options.getByRole('option', typeof option === 'string' ? { name: option, exact: true } : { name: option }).click();
  await expect(field).toHaveAttribute('aria-expanded', 'false');
}
