/**
 * The control that a person is on, to return to it later.
 * A pressed Quasar button hands the focus to a helper inside itself, which cannot take it back.
 */
export function focusedControl(): HTMLElement | undefined {
  const focused = document.activeElement;
  // A native control has no tabindex; the scroll area around it can have one.
  const control =
    focused?.closest('button, a[href], input, select, textarea, [tabindex]:not([tabindex^="-"])') ??
    focused;
  return control instanceof HTMLElement ? control : undefined;
}
