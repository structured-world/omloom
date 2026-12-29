/**
 * The control that a person is on, to return to it later.
 * A pressed Quasar button hands the focus to a helper inside itself, which cannot take it back.
 */
export function focusedControl(): HTMLElement | undefined {
  const focused = document.activeElement;
  const control = focused?.closest('[tabindex]:not([tabindex^="-"])') ?? focused;
  return control instanceof HTMLElement ? control : undefined;
}
