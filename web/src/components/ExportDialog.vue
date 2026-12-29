<script setup lang="ts">
import { ref, watch, onBeforeUnmount } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, requestMessage, type AssetRef, type model } from './api';
import { downloadCsv } from './csv-download';
import { present } from '@/services/present';

const props = defineProps<{
  targets: AssetRef[];
  columns: string[];
  options: { id: string; name: string }[];
  revision: bigint;
  includePrefixCidr: boolean;
}>();
const emit = defineEmits<{ close: []; refreshed: [revision: bigint] }>();
const { t } = useI18n();
/** The server refuses an export of more columns. */
const MAX_COLUMNS = 32;
const PREVIEW_LENGTH = 8192;

const columns = ref([...props.columns]);
const includeTitle = ref(props.includePrefixCidr);
const spreadsheet = ref(true);
const expected = ref(props.revision);
const prepared = ref<model.Download>();
const error = ref('');
const busy = ref(false);
let active: AbortController | undefined;

function invalidate() {
  active?.abort();
  active = undefined;
  prepared.value = undefined;
  busy.value = false;
  error.value = '';
}
watch([columns, spreadsheet, includeTitle], invalidate, { flush: 'sync' });
onBeforeUnmount(invalidate);

async function prepare(refresh: boolean) {
  if (!refresh && prepared.value) return;
  invalidate();
  const request = new AbortController();
  active = request;
  busy.value = true;
  try {
    const result = await call(
      {
        oneofKind: 'export',
        export: {
          selection: {
            oneofKind: 'selected',
            selected: present({
              targets: props.targets,
              columns: [...columns.value],
              expected: refresh ? undefined : expected.value,
              includePrefixCidr: includeTitle.value,
            }),
          },
          spreadsheet: spreadsheet.value,
        },
      },
      undefined,
      request.signal,
    );
    if (active !== request || request.signal.aborted) return;
    if (result.oneofKind !== 'download') throw Error(t('exportDialog.unavailable'));
    prepared.value = result.download;
    expected.value = result.download.revision;
    if (refresh) emit('refreshed', result.download.revision);
  } catch (failure) {
    if (active === request && !request.signal.aborted) error.value = requestMessage(failure);
  } finally {
    if (active === request) {
      active = undefined;
      busy.value = false;
    }
  }
}
</script>
<template>
  <Dialog :title="$t('exportDialog.title')" @close="emit('close')">
    <q-card-section class="q-gutter-y-md">
      <p>{{ $t('exportDialog.selected', { count: targets.length }) }}</p>
      <div role="group" class="row text-break" :aria-label="$t('exportDialog.columns')">
        <div class="col-12 text-weight-medium">{{ $t('exportDialog.columns') }}</div>
        <div v-for="field in options" :key="field.id" class="col-12 col-sm-6">
          <q-checkbox
            v-model="columns"
            :val="field.id"
            :label="field.name"
            :disable="columns.length >= MAX_COLUMNS && !columns.includes(field.id)"
          />
        </div>
      </div>
      <q-separator />
      <div class="column items-start">
        <q-checkbox
          v-if="includePrefixCidr && columns.includes('name') && !columns.includes('cidr')"
          v-model="includeTitle"
          :label="$t('exportDialog.includeCidr')"
        />
        <q-checkbox v-model="spreadsheet" :label="$t('exportDialog.protect')" />
      </div>
      <p v-if="!spreadsheet" class="text-grey-8">{{ $t('exportDialog.unprotected') }}</p>
      <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
        error
      }}</q-banner>
      <template v-if="prepared">
        <p role="status">
          {{
            $t('exportDialog.prepared', {
              count: targets.length,
              revision: prepared.revision.toString(),
            })
          }}
        </p>
        <p v-if="prepared.incomplete" role="status">{{ $t('exportDialog.incomplete') }}</p>
        <pre class="export-preview" :aria-label="$t('exportDialog.preview')">{{
          prepared.csv.slice(0, PREVIEW_LENGTH)
        }}</pre>
        <p v-if="prepared.csv.length > PREVIEW_LENGTH" class="text-grey-8">
          {{ $t('exportDialog.shortened') }}
        </p>
      </template>
    </q-card-section>
    <q-card-actions align="right">
      <q-btn
        flat
        rounded
        no-caps
        color="primary"
        :disable="busy || !columns.length"
        :label="$t('exportDialog.show')"
        @click="prepare(false)"
      />
      <q-btn
        flat
        rounded
        no-caps
        color="primary"
        :disable="busy || !columns.length"
        :label="$t('exportDialog.refresh')"
        @click="prepare(true)"
      />
      <q-btn
        unelevated
        rounded
        no-caps
        color="primary"
        :disable="!prepared || busy"
        :label="$t('exportDialog.download')"
        @click="prepared && downloadCsv(prepared.csv)"
      />
    </q-card-actions>
  </Dialog>
</template>
