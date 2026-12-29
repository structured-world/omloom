<script setup lang="ts">
import { ref, watch, onBeforeUnmount } from 'vue';
import Dialog from './FormDialog.vue';
import { call, type AssetRef, type model } from './api';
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
    const result = await call({ oneofKind: 'export', export: {
      selection: { oneofKind: 'selected', selected: present({
        targets: props.targets, columns: [...columns.value], expected: refresh ? undefined : expected.value,
        includePrefixCidr: includeTitle.value,
      })},
      spreadsheet: spreadsheet.value,
    }}, undefined, request.signal);
    if (active !== request || request.signal.aborted) return;
    if (result.oneofKind !== 'download') throw Error('Export unavailable.');
    prepared.value = result.download;
    expected.value = result.download.revision;
    if (refresh) emit('refreshed', result.download.revision);
  } catch (failure) {
    if (active === request && !request.signal.aborted) error.value = String(failure);
  } finally {
    if (active === request) { active = undefined; busy.value = false; }
  }
}
</script>
<template>
  <Dialog title="Fields and preview" @close="emit('close')">
    <p>{{ targets.length }} selected resources. Asset identity, incarnation and kind are always included.</p>
    <fieldset>
      <legend>Export columns</legend>
      <label v-for="field in options" :key="field.id" class="check">
        <input v-model="columns" type="checkbox" :value="field.id" :disabled="columns.length >= 32 && !columns.includes(field.id)">
        {{ field.name }}
      </label>
    </fieldset>
    <label v-if="includePrefixCidr && columns.includes('name') && !columns.includes('cidr')" class="check">
      <input v-model="includeTitle" type="checkbox"> Include prefix CIDR with Name
    </label>
    <label class="check"><input v-model="spreadsheet" type="checkbox"> Protect spreadsheet formulas</label>
    <p v-if="!spreadsheet" class="hint">Machine CSV may contain executable formulas if opened in a spreadsheet.</p>
    <p v-if="error" role="alert">{{ error }}</p>
    <template v-if="prepared">
      <p role="status">Prepared {{ targets.length }} resources at revision {{ prepared.revision.toString() }}.</p>
      <p v-if="prepared.incomplete" role="status">Some requested values are absent or unavailable.</p>
      <pre class="export-preview" aria-label="CSV preview">{{ prepared.csv.slice(0, 8192) }}</pre>
      <p v-if="prepared.csv.length > 8192" class="hint">Preview shortened. The download includes every selected resource.</p>
    </template>
    <div class="actions">
      <button :disabled="busy || !columns.length" @click="prepare(false)">Preview CSV</button>
      <button :disabled="busy || !columns.length" @click="prepare(true)">Refresh preview</button>
      <button class="primary" :disabled="!prepared || busy" @click="prepared && downloadCsv(prepared.csv)">Download CSV</button>
    </div>
  </Dialog>
</template>
