import { focusedControl } from './focused-control';

/** A browser takes the focus that a script gives for a step of the keyboard, so this remembers. */
let pointer = false;
let acts = 0;
/** Acts that go on from a place; a second Enter or click there only repeats the first one. */
let moves = 0;
const REPEATING = new Set(['Enter', ' ', 'Shift', 'Control', 'Alt', 'Meta']);
function pressed() {
  pointer = true;
  acts++;
}
function typed({ key, ctrlKey, altKey, metaKey }: KeyboardEvent) {
  pointer = false;
  acts++;
  // With a modifier it is a command, such as a step back in the history.
  if (!ctrlKey && !altKey && !metaKey && !REPEATING.has(key)) moves++;
}
window.addEventListener('pointerdown', pressed, { capture: true, passive: true });
window.addEventListener('keydown', typed, { capture: true, passive: true });

/** The person acts with a mouse or a finger now, and sees the place without a mark. */
export const byPointer = () => pointer;

const TEXT = 'input:not([type="checkbox"], [type="radio"]), textarea, [contenteditable="true"]';
/** A tree or a list keeps the focus itself and names the row that the keyboard is on. */
const rowIn = (control: HTMLElement | undefined) => control?.getAttribute('aria-activedescendant');

/**
 * Remembers where the person is now. The answer tells later whether they have gone on since, to
 * another control or within the same one. A closing menu or dialog moves the focus too, but
 * without an act of theirs.
 */
export function watchDeparture(): () => boolean {
  const before = { acts, moves };
  const left = focusedControl();
  const row = rowIn(left);
  return () => {
    const control = focusedControl();
    if (acts === before.acts || !control || control === document.body) return false;
    return (
      control !== left || moves > before.moves || rowIn(control) !== row || control.matches(TEXT)
    );
  };
}

/** Moves the focus for the person, and shows where it is only to one at the keyboard. */
export function giveFocus(element: HTMLElement | null | undefined, options?: FocusOptions) {
  element?.focus({ ...options, focusVisible: !pointer });
}
