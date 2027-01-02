import { onUnmounted, type Ref } from 'vue';
import { onBeforeRouteUpdate, useRouter } from 'vue-router';

/** Back leaves a screen that is `open` over the page, and not the page behind it. */
export function useBackCloses(open: Ref<boolean>) {
  const router = useRouter();
  let returning: string | undefined;
  onUnmounted(
    router.options.history.listen((to) => {
      returning = router.resolve(to).fullPath;
    }),
  );
  onUnmounted(
    router.afterEach(() => {
      returning = undefined;
    }),
  );
  onBeforeRouteUpdate((to) => {
    if (!open.value || to.fullPath !== returning) return true;
    open.value = false;
    return false;
  });
}
