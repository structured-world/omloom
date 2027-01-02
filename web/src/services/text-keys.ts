/**
 * Takes a key pressed in a text field for an action of the page. While a word is being composed,
 * the key belongs to the input method, which chooses among its candidates with it.
 */
export function takeKey(event: KeyboardEvent, act: () => unknown) {
  if (event.isComposing) return;
  event.preventDefault();
  void act();
}
