import type { QBtnDropdown } from 'quasar';
import { nextTick, type Ref } from 'vue';

/** Focus handling of a menu whose entries can open a dialog. */
export function useActionMenu(menu: Readonly<Ref<QBtnDropdown | null>>) {
  /**
   * Returns the focus to the button that names the menu. Quasar would return it to
   * the part of the button that a pointer pressed, which has no name and no outline.
   */
  async function returnFocus(event?: Event & { qClickOutside?: boolean }) {
    // A press elsewhere has already chosen where the focus goes.
    if (event?.qClickOutside) return;
    await nextTick();
    const button: unknown = menu.value?.$el;
    if (button instanceof HTMLElement) button.focus();
  }
  /** The focus is back before the action runs, so a dialog knows where to return it. */
  async function runFromMenu(action: () => void) {
    menu.value?.hide();
    await nextTick();
    action();
  }
  return { returnFocus, runFromMenu };
}
