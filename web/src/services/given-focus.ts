/** A browser takes the focus that a script gives for a step of the keyboard, so this remembers. */
let pointer = false;
window.addEventListener('pointerdown', () => (pointer = true), { capture: true, passive: true });
window.addEventListener('keydown', () => (pointer = false), { capture: true, passive: true });

/** The person acts with a mouse or a finger now, and sees the place without a mark. */
export const byPointer = () => pointer;

/** Moves the focus for the person, and shows where it is only to one at the keyboard. */
export function giveFocus(element: HTMLElement | null | undefined, options?: FocusOptions) {
  element?.focus({ ...options, focusVisible: !pointer });
}
