<script setup lang="ts">
import { storeToRefs } from 'pinia';
import { computed, ref, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { useRoute } from 'vue-router';
import WorkspaceNavigation from '@/components/WorkspaceNavigation.vue';
import ResourceSearch from '@/components/ResourceSearch.vue';
import { model } from '@/components/api';
import { workspaceViews } from '@/components/workspace-views';
import type { Distinctions } from '@/composables/use-resource-context';
import type { ResourceEntry, Scope } from '@/composables/use-resource-navigator';
import { useWorkspaceWidth } from '@/composables/use-workspace-width';
import { useWorkspaceStore } from '@/stores/workspace';

/** What the navigation asks of the page: it owns the selection and the open forms. */
interface WorkspaceCommands {
  selectView: (view: model.View) => unknown;
  saveView: () => unknown;
  openView: (view: model.SavedView) => unknown;
  refresh: () => unknown;
  scope: Scope | undefined;
  openFound: (
    entry: ResourceEntry,
    words: Distinctions,
    opener: () => HTMLElement | undefined,
  ) => unknown;
}
const page = useTemplateRef<WorkspaceCommands>('page');
/** Kept here, since an open card takes the header of a phone away together with the search. */
const searched = ref('');
const phoneSearch = useTemplateRef<InstanceType<typeof ResourceSearch>>('phoneSearch');
const headerSearch = useTemplateRef<InstanceType<typeof ResourceSearch>>('headerSearch');
function openFound(entry: ResourceEntry, words: Distinctions) {
  // Whichever is there by the time the person comes back.
  const opener = () => (phoneSearch.value ?? headerSearch.value)?.control();
  page.value?.openFound(entry, words, opener);
}
const route = useRoute();
const { t } = useI18n();
const { phone, compact } = useWorkspaceWidth();
const {
  identity,
  views,
  loading,
  detailOnly,
  navigationOpen,
  navigationWidth: width,
} = storeToRefs(useWorkspaceStore());

const view = computed((): model.View => Number(route.query.view ?? model.View.OVERVIEW));
const title = computed(() => {
  const name = workspaceViews.find((item) => item.view === view.value)?.name;
  return t(name ? `workspace.views.${name}.title` : 'workspace.inventory.label');
});
const savedView = computed(() =>
  typeof route.query.saved === 'string' ? route.query.saved : undefined,
);

const NARROWEST = 248;
const WIDEST = 560;
const STEP = 16;
function resize(next: number) {
  width.value = Math.min(WIDEST, Math.max(NARROWEST, next));
}
let grabbed = 0;
function drag({ isFirst, offset }: { isFirst?: boolean; offset?: { x?: number } }) {
  if (isFirst) grabbed = width.value;
  resize(grabbed + (offset?.x ?? 0));
}
</script>

<template>
  <q-layout view="Lhh lpR fff" class="workspace">
    <q-drawer
      v-if="!phone"
      :model-value="navigationOpen"
      behavior="desktop"
      :width="width"
      bordered
    >
      <div class="full-height relative-position overflow-hidden">
        <WorkspaceNavigation
          :view="view"
          :saved-views="views"
          :saved-view="savedView"
          :identity="identity"
          :phone="false"
          @select="page?.selectView($event)"
          @save="page?.saveView()"
          @open="page?.openView($event)"
        >
          <!-- The page puts its resource tree here: it owns the selection that the tree shows. -->
          <div id="workspace-tree" class="col column no-wrap" />
        </WorkspaceNavigation>
        <div
          v-touch-pan.horizontal.prevent.mouse="drag"
          class="navigation-edge"
          role="separator"
          tabindex="0"
          aria-orientation="vertical"
          :aria-label="$t('workspace.navigation.width')"
          :aria-valuenow="width"
          :aria-valuemin="NARROWEST"
          :aria-valuemax="WIDEST"
          @keydown.left.prevent="resize(width - STEP)"
          @keydown.right.prevent="resize(width + STEP)"
        />
      </div>
    </q-drawer>
    <q-header v-if="!detailOnly" bordered class="workspace-header text-dark">
      <WorkspaceNavigation
        v-if="phone"
        :view="view"
        :saved-views="views"
        :saved-view="savedView"
        :identity="identity"
        phone
        @select="page?.selectView($event)"
        @save="page?.saveView()"
        @open="page?.openView($event)"
      >
        <template #search>
          <ResourceSearch
            ref="phoneSearch"
            v-model:term="searched"
            :scope="page?.scope"
            phone
            @open="openFound"
          />
        </template>
      </WorkspaceNavigation>
      <q-toolbar v-else class="workspace-gutter">
        <q-btn
          flat
          round
          class="q-mr-sm"
          :icon="navigationOpen ? 'o_menu_open' : 'o_menu'"
          :aria-expanded="navigationOpen"
          :aria-label="
            $t(navigationOpen ? 'workspace.navigation.hide' : 'workspace.navigation.show')
          "
          @click="navigationOpen = !navigationOpen"
        />
        <!-- In a narrow header the search takes its place; the page below has the same title. -->
        <q-breadcrumbs v-if="!compact">
          <q-breadcrumbs-el :label="$t('workspace.title')" />
          <q-breadcrumbs-el :label="title" />
        </q-breadcrumbs>
        <q-space />
        <ResourceSearch
          ref="headerSearch"
          v-model:term="searched"
          class="q-mx-md"
          :scope="page?.scope"
          :phone="false"
          @open="openFound"
        />
        <q-btn
          flat
          :rounded="!compact"
          :round="compact"
          no-caps
          icon="o_refresh"
          :label="compact ? undefined : $t('workspace.refresh')"
          :aria-label="$t('workspace.refresh')"
          :disable="loading"
          @click="page?.refresh()"
          ><q-tooltip v-if="compact">{{ $t('workspace.refresh') }}</q-tooltip></q-btn
        >
      </q-toolbar>
    </q-header>
    <q-page-container>
      <router-view #default="{ Component }">
        <component :is="Component" ref="page" />
      </router-view>
    </q-page-container>
  </q-layout>
</template>
