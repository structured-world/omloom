<script setup lang="ts">
import { computed } from 'vue';
import type { model } from './api';
import SavedViews from './SavedViews.vue';
import { workspaceViews } from './workspace-views';

const props = defineProps<{
  view: model.View;
  savedViews: model.SavedView[];
  /** The saved view that is open. */
  savedView: string | undefined;
  identity?: model.Identity | undefined;
  /** One scrolling row above the page instead of a column beside it. */
  phone: boolean;
}>();
const emit = defineEmits<{ select: [view: model.View]; save: []; open: [view: model.SavedView] }>();
const current = computed(() => workspaceViews.find((item) => item.view === props.view)?.name);
</script>

<template>
  <div
    class="workspace-navigation column no-wrap"
    :class="phone ? 'q-gutter-y-sm q-py-sm' : 'full-height q-py-md'"
  >
    <div :class="phone ? 'row items-center justify-between no-wrap' : 'q-px-md'">
      <a class="brand" href="#/">omloom</a>
      <div v-if="phone" class="col row items-center justify-end no-wrap">
        <slot name="search" />
        <SavedViews
          class="narrowing"
          :views="savedViews"
          :active="savedView"
          @save="emit('save')"
          @open="emit('open', $event)"
        />
      </div>
    </div>
    <nav
      :aria-label="$t('workspace.views.label')"
      :class="phone ? 'row no-wrap items-start scroll' : 'row no-wrap justify-between q-px-sm'"
      class="workspace-views"
    >
      <template v-if="phone">
        <q-btn
          v-for="item in workspaceViews"
          :key="item.view"
          flat
          rounded
          no-caps
          no-wrap
          class="col-auto"
          :icon="item.icon"
          :label="$t(`workspace.views.${item.name}.title`)"
          :aria-pressed="view === item.view"
          @click="emit('select', item.view)"
        />
      </template>
      <template v-else>
        <q-btn
          v-for="item in workspaceViews"
          :key="item.view"
          flat
          round
          :icon="item.icon"
          :aria-label="$t(`workspace.views.${item.name}.title`)"
          :aria-pressed="view === item.view"
          @click="emit('select', item.view)"
          ><q-tooltip>{{ $t(`workspace.views.${item.name}.title`) }}</q-tooltip></q-btn
        >
      </template>
    </nav>
    <template v-if="!phone">
      <div class="row items-center no-wrap q-px-md q-pt-sm">
        <strong class="col ellipsis">{{
          current && $t(`workspace.views.${current}.title`)
        }}</strong>
        <!-- The tree below puts its action here. -->
        <div id="workspace-tree-actions" />
      </div>
      <div class="q-px-xs q-mb-sm">
        <SavedViews
          class="full-width"
          :views="savedViews"
          :active="savedView"
          @save="emit('save')"
          @open="emit('open', $event)"
        />
      </div>
      <slot />
      <div class="fixture q-px-md">
        <q-badge rounded color="primary" class="q-mr-xs" role="presentation" />{{
          $t('workspace.session.local')
        }}
        <strong>{{ identity?.name ?? $t('workspace.session.connecting') }}</strong>
        <small>{{ $t('workspace.session.fixture', { name: identity?.fixture ?? '' }) }}</small>
      </div>
    </template>
  </div>
</template>
