import { computed } from 'vue';
import { useQuasar } from 'quasar';

/** The arrangements of the workspace. The style sheets change at the same widths. */
export function useWorkspaceWidth() {
  const { screen } = useQuasar();
  return {
    /** One column: a list, then a dedicated screen for the opened resource. */
    phone: computed(() => screen.width <= 700),
    /** Secondary actions move into a menu. */
    compact: computed(() => screen.width <= 1100),
  };
}
