<script setup lang="ts">
import type { QBtnDropdown } from 'quasar';
import { computed, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { useActionMenu } from '@/composables/use-action-menu';
import { useWorkspaceWidth } from '@/composables/use-workspace-width';
import type { model } from './api';

const props = defineProps<{
  identity?: model.Identity | undefined;
  loading: boolean;
  exporting: boolean;
  /** Undefined where the view has no spatial presentation. */
  scene?: boolean | undefined;
}>();
type Action = 'scene' | 'refresh' | 'export' | 'importCsv' | 'importHost' | 'schema' | 'create';
const emit = defineEmits<{ run: [action: Action] }>();
const { t } = useI18n();
const { phone, compact } = useWorkspaceWidth();

const actions = computed(() => {
  const { identity, loading, exporting, scene } = props;
  const all: {
    id: Action;
    label: string;
    shown: boolean;
    disable?: boolean;
    pressed?: boolean | undefined;
  }[] = [
    {
      id: 'scene',
      label: t('workspace.actions.scene'),
      shown: scene !== undefined,
      pressed: scene,
    },
    // Wider screens keep this action in the page header.
    { id: 'refresh', label: t('workspace.refreshInventory'), shown: phone.value, disable: loading },
    {
      id: 'export',
      label: t('workspace.actions.export'),
      shown: true,
      disable: loading || exporting,
    },
    { id: 'importCsv', label: t('workspace.actions.importCsv'), shown: !!identity?.writable },
    { id: 'importHost', label: t('workspace.actions.importHost'), shown: !!identity?.writable },
    { id: 'schema', label: t('workspace.actions.schema'), shown: !!identity?.schemaAdmin },
  ];
  return all.filter((action) => action.shown);
});
const firstEnabled = computed(() => actions.value.find((action) => !action.disable)?.id);
const menu = useTemplateRef<QBtnDropdown>('menu');
const { returnFocus, runFromMenu } = useActionMenu(menu);
</script>

<template>
  <div class="row items-center q-gutter-sm">
    <template v-if="!compact">
      <q-btn
        v-for="action in actions"
        :key="action.id"
        outline
        rounded
        no-caps
        color="primary"
        :label="action.label"
        :disable="action.disable"
        :aria-pressed="action.pressed"
        @click="emit('run', action.id)"
      />
    </template>
    <q-btn
      v-if="identity?.writable"
      unelevated
      rounded
      no-caps
      color="primary"
      :label="$t('workspace.actions.create')"
      :disable="loading"
      @click="emit('run', 'create')"
    />
    <!-- Without motion: a choice made during it would leave the focus in the closed menu. -->
    <q-btn-dropdown
      v-if="compact"
      ref="menu"
      no-refocus
      :transition-duration="0"
      @before-hide="returnFocus"
      outline
      rounded
      no-caps
      color="primary"
      :label="$t('workspace.actions.more')"
      :toggle-aria-label="$t('workspace.actions.more')"
    >
      <div class="column q-pa-sm q-gutter-y-xs">
        <q-btn
          v-for="action in actions"
          :key="action.id"
          flat
          rounded
          no-caps
          align="left"
          :autofocus="action.id === firstEnabled || undefined"
          :label="action.label"
          :disable="action.disable"
          :aria-pressed="action.pressed"
          @click="runFromMenu(() => emit('run', action.id))"
        />
      </div>
    </q-btn-dropdown>
  </div>
</template>
