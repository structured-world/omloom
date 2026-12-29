<script setup lang="ts">
import { onScopeDispose, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import {
  AssetKind as K,
  call,
  identityName,
  key,
  label,
  requestMessage,
  type AssetRef,
  type model,
} from './api';
import { present } from '@/services/present';

const props = defineProps<{
  query: model.Query;
  refresh: number;
  selected?: AssetRef | undefined;
  ancestors: string[];
}>();
const emit = defineEmits<{ select: [item: model.Item]; inspect: [target: AssetRef] }>();
const containers = new Set([
  K.SITE,
  K.LOCATION,
  K.RACK,
  K.DEVICE,
  K.VIRTUAL_MACHINE,
  K.SOFTWARE_INSTALLATION,
  K.SERVICE,
  K.WORKLOAD,
  K.CONTAINER,
  K.INTERFACE,
  K.PORT,
  K.PHYSICAL_COMPONENT,
  K.PHYSICAL_POSITION,
  K.ADDRESS_SPACE,
  K.PREFIX,
  K.L2_DOMAIN,
  K.SOFTWARE_PRODUCT,
]);
const { t } = useI18n();
const items = ref<model.Item[]>([]);
const next = ref<string>();
const cursor = ref<string>();
const expanded = ref(new Set<string>());
const loading = ref(false);
const error = ref('');
let request: AbortController | undefined;
onScopeDispose(() => request?.abort());

async function load(position?: string) {
  request?.abort();
  const controller = new AbortController();
  request = controller;
  loading.value = true;
  error.value = '';
  try {
    const result = await call(
      { oneofKind: 'query', query: present({ ...props.query, cursor: position }) },
      undefined,
      controller.signal,
    );
    if (controller.signal.aborted) return;
    if (result.oneofKind !== 'page') throw Error(t('workspace.tree.unavailable'));
    items.value = result.page.items.filter(
      (item) => item.target && !props.ancestors.includes(key(item.target)),
    );
    next.value = result.page.next;
    cursor.value = position;
    const visible = new Set(items.value.map((item) => key(item.target)));
    for (const target of expanded.value) if (!visible.has(target)) expanded.value.delete(target);
  } catch (failure) {
    if (!controller.signal.aborted) error.value = requestMessage(failure);
  } finally {
    if (!controller.signal.aborted) loading.value = false;
  }
}
function select(item: model.Item) {
  if (!item.target) return;
  if (containers.has(item.kind) && ![K.L2_DOMAIN, K.SOFTWARE_PRODUCT].includes(item.kind))
    emit('select', item);
  else emit('inspect', item.target);
}
function toggle(target: string) {
  if (!expanded.value.delete(target)) expanded.value.add(target);
}
// Continuations belong to the previous inventory revision. Reload the first
// page while retaining expansion for identities still present on that page.
watch(
  () => props.refresh,
  () => void load(),
  { immediate: true },
);
</script>

<template>
  <p v-if="loading" role="status">{{ $t('workspace.tree.loading') }}</p>
  <p v-else-if="error" role="alert">
    {{ error }}
    <q-btn
      flat
      rounded
      no-caps
      color="primary"
      :label="$t('workspace.tree.reload')"
      @click="load()"
    />
  </p>
  <p v-else-if="!items.length && !next" class="text-grey-8">{{ $t('workspace.tree.empty') }}</p>
  <!-- QTree keeps every loaded node; a level here is one page that the server may replace. -->
  <q-list v-if="!error && items.length" tag="ul" class="network-tree">
    <li v-for="item in items" :key="key(item.target)">
      <div class="row items-center no-wrap">
        <q-btn
          v-if="containers.has(item.kind) && ancestors.length < 12"
          flat
          round
          :icon="expanded.has(key(item.target)) ? 'o_remove' : 'o_add'"
          :aria-label="
            $t(
              expanded.has(key(item.target)) ? 'workspace.tree.collapse' : 'workspace.tree.expand',
              { name: identityName(item) },
            )
          "
          :aria-expanded="expanded.has(key(item.target))"
          @click="toggle(key(item.target))"
        />
        <q-btn
          flat
          rounded
          no-caps
          align="left"
          class="text-break"
          :label="identityName(item)"
          :aria-current="key(item.target) === key(selected) ? 'true' : undefined"
          @click="select(item)"
        />
        <small>{{ label(item.kind) }}</small>
      </div>
      <NetworkTree
        v-if="expanded.has(key(item.target))"
        :key="key(item.target)"
        :query="present({ ...query, focus: item.target })"
        :refresh="refresh"
        :selected="selected"
        :ancestors="[...ancestors, key(item.target)]"
        @select="emit('select', $event)"
        @inspect="emit('inspect', $event)"
      />
    </li>
  </q-list>
  <div v-if="!error && (cursor || next)">
    <q-btn
      v-if="cursor"
      flat
      rounded
      no-caps
      color="primary"
      :disable="loading"
      :label="$t('workspace.tree.first')"
      @click="load()"
    />
    <q-btn
      v-if="next"
      flat
      rounded
      no-caps
      color="primary"
      :disable="loading"
      :label="$t('workspace.tree.more')"
      @click="load(next)"
    />
  </div>
</template>
