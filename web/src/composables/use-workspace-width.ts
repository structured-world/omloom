import { computed } from 'vue';
import { storeToRefs } from 'pinia';
import { useQuasar } from 'quasar';
import { useWorkspaceStore } from '@/stores/workspace';

/** The arrangements of the workspace. The style sheets change at the same widths. */
export function useWorkspaceWidth() {
  const { screen } = useQuasar();
  const { navigationOpen, navigationWidth } = storeToRefs(useWorkspaceStore());
  const phone = computed(() => screen.width <= 700);
  /** What the navigation beside the page leaves to it. */
  const page = computed(() =>
    phone.value || !navigationOpen.value ? screen.width : screen.width - navigationWidth.value,
  );
  return {
    /** One column: a list, then a dedicated screen for the opened resource. */
    phone,
    /** Secondary actions move into a menu; below the second width they would need two lines. */
    compact: computed(() => screen.width <= 1100 || page.value <= 960),
  };
}
