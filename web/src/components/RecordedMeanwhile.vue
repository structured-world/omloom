<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import type { DraftConflict } from '@/services/merge-draft';

const props = defineProps<{
  conflicts: DraftConflict[];
  label: (path: string) => string;
  /** Names a value that is not shown as it is stored, such as an enum. */
  text?: (path: string, value: unknown) => string | undefined;
  disable?: boolean;
}>();
const emit = defineEmits<{ take: [path: string] }>();
const { t } = useI18n();

function shown(path: string, stored: unknown) {
  const value = props.text?.(path, stored) ?? stored;
  if (typeof value === 'boolean') return t(value ? 'live.recorded.yes' : 'live.recorded.no');
  if (typeof value === 'number') return value.toString();
  return typeof value === 'string' && value ? value : t('live.recorded.empty');
}
const fields = computed(() =>
  props.conflicts.map(({ path, value }) => ({
    path,
    field: props.label(path),
    value: shown(path, value),
  })),
);
</script>

<template>
  <!-- The status region stays in the form, so assistive technology announces what appears in it. -->
  <div role="status">
    <q-banner v-if="fields.length" rounded class="bg-warning text-dark">
      <p>{{ $t('live.recorded.hint') }}</p>
      <ul class="q-ma-none q-pl-md">
        <li v-for="{ path, field, value } in fields" :key="path">
          {{ $t('live.recorded.value', { field, value }) }}
          <q-btn
            flat
            dense
            rounded
            no-caps:disable="disable"
            :label="$t('live.recorded.use')"
            :aria-label="$t('live.recorded.useFor', { field })"
            @click="emit('take', path)"
          />
        </li>
      </ul>
    </q-banner>
  </div>
</template>
