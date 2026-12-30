import { acceptHMRUpdate, defineStore } from 'pinia';
import { ref } from 'vue';
import { call, type model } from '@/components/api';

/** What the layout and the page both show: who works here, with which saved views and fields. */
export const useWorkspaceStore = defineStore('workspace', () => {
  const identity = ref<model.Identity>();
  const definitions = ref<model.Definition[]>([]);
  const views = ref<model.SavedView[]>([]);
  /** The page reads what the person asked for; what is on the screen stays until it arrives. */
  const loading = ref(false);
  /** The opened resource takes the whole phone screen, without the header. */
  const detailOnly = ref(false);
  /** The column beside the page is open, with room for what the page puts into it. */
  const navigationOpen = ref(true);
  const navigationWidth = ref(280);

  async function readSession() {
    const [who, fields, saved] = await Promise.all([
      call({ oneofKind: 'identity', identity: {} }),
      call({ oneofKind: 'definitions', definitions: {} }),
      call({ oneofKind: 'views', views: {} }),
    ]);
    if (who.oneofKind === 'identity') identity.value = who.identity;
    if (fields.oneofKind === 'definitions') definitions.value = fields.definitions.items;
    if (saved.oneofKind === 'views') views.value = saved.views.items;
  }
  return {
    identity,
    definitions,
    views,
    loading,
    detailOnly,
    navigationOpen,
    navigationWidth,
    readSession,
  };
});

if (import.meta.hot) import.meta.hot.accept(acceptHMRUpdate(useWorkspaceStore, import.meta.hot));
