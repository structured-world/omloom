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

/** How often the person has moved the page itself, not a list in it. */
let scrolls = 0;
/**
 * Where they have just asked for a scroll, until it comes or their next press does something else.
 * Without that the page moves by a script or with its contents.
 */
let steered: Node | undefined;
const SCROLLING = new Set(['PageUp', 'PageDown', 'Home', 'End', 'ArrowUp', 'ArrowDown', ' ']);
const steer = (at: EventTarget | null) => (steered = at instanceof Node ? at : undefined);
window.addEventListener('touchmove', ({ target }) => steer(target), {
  capture: true,
  passive: true,
});
window.addEventListener(
  'wheel',
  // With Ctrl it changes the zoom, and a sideways one is a step in the history.
  ({ target, deltaX, deltaY, ctrlKey }) => {
    if (!ctrlKey && Math.abs(deltaY) > Math.abs(deltaX)) steer(target);
  },
  { capture: true, passive: true },
);
window.addEventListener(
  'pointerdown',
  // The scroll bar of the page belongs to its root element.
  ({ target }) => steer(target === document.documentElement ? target : null),
  { capture: true, passive: true },
);
// Not in the capture phase: a control that uses the key for itself has prevented the scroll by then.
window.addEventListener('keydown', ({ target, key, defaultPrevented }) =>
  steer(!defaultPrevented && SCROLLING.has(key) ? target : null),
);
window.addEventListener(
  'scroll',
  ({ target }) => {
    if (!steered) return;
    if (target === document) scrolls++;
    // Only a list around the place can have answered; another one was moved by a script.
    else if (!(target instanceof Node && target.contains(steered))) return;
    steered = undefined;
  },
  { capture: true, passive: true },
);

/** The person acts with a mouse or a finger now, and sees the place without a mark. */
export const byPointer = () => pointer;

const TEXT = 'input:not([type="checkbox"], [type="radio"]), textarea, [contenteditable="true"]';
/** A tree or a list keeps the focus itself and names the row that the keyboard is on. */
const rowIn = (control: HTMLElement | undefined) => control?.getAttribute('aria-activedescendant');

/** What the person has done since an answer was asked for. */
export interface Departure {
  /** They have gone on, so the answer moves neither their focus nor the page. */
  gone: () => boolean;
  /** They have moved the page and stay at the control: the focus may follow, the page may not. */
  scrolled: () => boolean;
}

/**
 * Remembers where the person is now. The answer tells later whether they have gone on since, to
 * another control or within the same one. A closing menu or dialog moves the focus too, but
 * without an act of theirs.
 */
export function watchDeparture(): Departure {
  const before = { acts, moves, scrolls };
  // The key or the wheel that came before the question is no answer to it.
  steered = undefined;
  const left = focusedControl();
  const row = rowIn(left);
  return {
    gone: () => {
      const control = focusedControl();
      if (acts === before.acts || !control || control === document.body) return false;
      return (
        control !== left || moves > before.moves || rowIn(control) !== row || control.matches(TEXT)
      );
    },
    scrolled: () => scrolls > before.scrolls,
  };
}

/** Moves the focus for the person, and shows where it is only to one at the keyboard. */
export function giveFocus(element: HTMLElement | null | undefined, options?: FocusOptions) {
  element?.focus({ ...options, focusVisible: !pointer });
}
