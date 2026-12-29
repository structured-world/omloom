<script setup lang="ts">
import { storeToRefs } from 'pinia';
import { computed, ref, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { useRoute } from 'vue-router';
import WorkspaceNavigation from '@/components/WorkspaceNavigation.vue';
import { model } from '@/components/api';
import { workspaceViews } from '@/components/workspace-views';
import { useWorkspaceWidth } from '@/composables/use-workspace-width';
import { useWorkspaceStore } from '@/stores/workspace';

/** What the navigation asks of the page: it owns the selection and the open forms. */
interface WorkspaceCommands {
  selectView: (view: model.View) => unknown;
  saveView: () => unknown;
  openView: (view: model.SavedView) => unknown;
  refresh: () => unknown;
}
const page = useTemplateRef<WorkspaceCommands>('page');
const route = useRoute();
const { t } = useI18n();
const { phone } = useWorkspaceWidth();
const { identity, views, loading, detailOnly } = storeToRefs(useWorkspaceStore());

const search = ref('');
const view = computed((): model.View => Number(route.query.view ?? model.View.OVERVIEW));
const title = computed(() => {
  const name = workspaceViews.find((item) => item.view === view.value)?.name;
  return t(name ? `workspace.views.${name}.title` : 'workspace.inventory.label');
});
</script>

<template>
  <q-layout view="Lhh lpR fff" class="workspace">
    <q-drawer v-if="!phone" :model-value="true" behavior="desktop" :width="232" bordered>
      <WorkspaceNavigation
        v-model:search="search"
        :view="view"
        :saved-views="views"
        :identity="identity"
        :phone="false"
        @select="page?.selectView($event)"
        @save="page?.saveView()"
        @open="page?.openView($event)"
      />
    </q-drawer>
    <q-header v-if="!detailOnly" bordered class="workspace-header text-dark">
      <WorkspaceNavigation
        v-if="phone"
        v-model:search="search"
        :view="view"
        :saved-views="views"
        :identity="identity"
        phone
        @select="page?.selectView($event)"
        @save="page?.saveView()"
        @open="page?.openView($event)"
      />
      <q-toolbar v-else class="workspace-gutter">
        <q-breadcrumbs>
          <q-breadcrumbs-el :label="$t('workspace.title')" />
          <q-breadcrumbs-el :label="title" />
        </q-breadcrumbs>
        <q-space />
        <q-btn
          flat
          rounded
          no-caps
          icon="o_refresh"
          :label="$t('workspace.refresh')"
          :disable="loading"
          @click="page?.refresh()"
        />
      </q-toolbar>
    </q-header>
    <q-page-container>
      <router-view #default="{ Component }">
        <component :is="Component" ref="page" />
      </router-view>
    </q-page-container>
  </q-layout>
</template>
