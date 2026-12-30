<script setup lang="ts">
import type { QBtnDropdown } from 'quasar';
import { computed, ref, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { useActionMenu } from '@/composables/use-action-menu';
import type { model } from './api';

const props = defineProps<{ views: model.SavedView[]; active: string | undefined }>();
const emit = defineEmits<{ save: []; open: [view: model.SavedView] }>();
const { t } = useI18n();
const search = ref('');
const matching = computed(() => {
  const term = search.value.toLocaleLowerCase();
  return props.views.filter((view) => view.name.toLocaleLowerCase().includes(term));
});
const caption = computed(() => {
  const name = props.views.find((view) => view.id === props.active)?.name;
  return name ? t('workspace.saved.current', { name }) : t('workspace.saved.title');
});
const menu = useTemplateRef<QBtnDropdown>('menu');
const { returnFocus, runFromMenu } = useActionMenu(menu);
</script>

<template>
  <!-- Without motion: a choice made during it would leave the focus in the closed menu. -->
  <q-btn-dropdown
    ref="menu"
    flat
    rounded
    no-caps
    no-refocus
    align="left"
    icon="o_bookmark_border"
    class="saved-views"
    :transition-duration="0"
    :toggle-aria-label="caption"
    @before-hide="returnFocus"
  >
    <template #label>
      <span class="ellipsis">{{ caption }}</span>
    </template>
    <div class="saved-views-menu column no-wrap q-pa-sm q-gutter-y-xs">
      <q-btn
        flat
        rounded
        no-caps
        autofocus
        align="left"
        color="primary"
        icon="o_add"
        :label="$t('workspace.saved.save')"
        @click="runFromMenu(() => emit('save'))"
      />
      <q-input
        v-if="views.length"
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
        :aria-pressed="item.id === active"
        :label="`${item.audiences.length ? '♧' : '◦'} ${item.name}`"
        @click="runFromMenu(() => emit('open', item))"
      />
      <p v-if="!matching.length" class="text-caption q-pa-sm q-mb-none">
        {{ $t(views.length ? 'workspace.saved.noMatch' : 'workspace.saved.empty') }}
      </p>
    </div>
  </q-btn-dropdown>
</template>
