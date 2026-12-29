<script setup lang="ts">
import { computed } from 'vue';
import type { model } from './api';
import { workspaceViews } from './workspace-views';

const props = defineProps<{
  view: model.View;
  savedViews: model.SavedView[];
  identity?: model.Identity | undefined;
  /** One scrolling row above the page instead of a column beside it. */
  phone: boolean;
}>();
const emit = defineEmits<{ select: [view: model.View]; save: []; open: [view: model.SavedView] }>();
const search = defineModel<string>('search', { required: true });
const matching = computed(() => {
  const term = search.value.toLocaleLowerCase();
  return props.savedViews.filter((view) => view.name.toLocaleLowerCase().includes(term));
});
</script>

<template>
  <div
    class="workspace-navigation column no-wrap"
    :class="phone ? 'q-gutter-y-sm q-py-sm' : 'full-height q-px-md q-py-lg'"
  >
    <a class="brand" href="#/"
      >omloom<span v-if="!phone">{{ $t('workspace.tagline') }}</span></a
    >
    <p v-if="!phone" class="nav-caption">{{ $t('workspace.title') }}</p>
    <nav
      :aria-label="$t('workspace.views.label')"
      :class="phone ? 'row no-wrap items-start scroll' : 'column'"
      class="workspace-views"
    >
      <q-btn
        v-for="item in workspaceViews"
        :key="item.view"
        flat
        rounded
        no-caps
        no-wrap
        align="left"
        class="col-auto"
        :icon="item.icon"
        :label="$t(`workspace.views.${item.name}.title`)"
        :aria-pressed="view === item.view"
        @click="emit('select', item.view)"
      />
    </nav>
    <div v-if="!phone" class="row items-center justify-between q-mt-lg">
      <p class="nav-caption q-mb-none">{{ $t('workspace.saved.title') }}</p>
      <q-btn
        flat
        round
        icon="o_add"
        :aria-label="$t('workspace.saved.save')"
        @click="emit('save')"
      />
    </div>
    <q-input
      v-if="savedViews.length"
      v-model="search"
      outlined
      dense
      maxlength="100"
      :label="$t('workspace.saved.find')"
    />
    <q-btn
      v-for="item in matching"
      :key="item.id"
      flat
      rounded
      no-caps
      align="left"
      class="col-auto text-break"
      :label="`${item.audiences.length ? '♧' : '◦'} ${item.name}`"
      @click="emit('open', item)"
    />
    <template v-if="!phone">
      <p v-if="!savedViews.length" class="text-caption q-py-sm">
        {{ $t('workspace.saved.empty') }}
      </p>
      <p v-else-if="!matching.length" class="text-caption q-py-sm">
        {{ $t('workspace.saved.noMatch') }}
      </p>
      <q-space />
      <div class="fixture">
        <q-badge rounded color="primary" class="q-mr-xs" role="presentation" />{{
          $t('workspace.session.local')
        }}
        <strong>{{ identity?.name ?? $t('workspace.session.connecting') }}</strong>
        <small>{{ $t('workspace.session.fixture', { name: identity?.fixture ?? '' }) }}</small>
      </div>
    </template>
  </div>
</template>
