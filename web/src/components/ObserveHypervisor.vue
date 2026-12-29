<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, model, requestMessage } from './api';

const props = defineProps<{ currentName?: string | undefined }>();
const emit = defineEmits<{
  use: [value: { name?: string | undefined; addresses: model.InitialAddress[] }];
}>();
const { t } = useI18n();

const endpoint = ref('');
const method = ref<'none' | 'login' | 'token'>('none');
const username = ref('');
const password = ref('');
const tokenId = ref('');
const tokenSecret = ref('');
const busy = ref(false);
const error = ref('');
const preview = ref<model.ObservationPreview>();
const nodeIndex = ref<number>();
const includeName = ref(false);
const selected = ref<number[]>([]);

const methods = computed(() =>
  (['none', 'login', 'token'] as const).map((value) => ({
    value,
    label: t(`observeHypervisor.methods.${value}`),
  })),
);
const node = computed(() =>
  nodeIndex.value === undefined ? undefined : preview.value?.nodes[nodeIndex.value],
);
watch(endpoint, () => {
  preview.value = undefined;
  error.value = '';
});
watch(
  () => props.currentName,
  () => {
    includeName.value = false;
  },
);
watch(node, (value) => {
  selected.value = value && value.addresses.length <= 16 ? value.addresses.map((_, i) => i) : [];
});

async function observe() {
  if (busy.value || !endpoint.value.trim()) return;
  busy.value = true;
  error.value = '';
  preview.value = undefined;
  try {
    const reply = await call({
      oneofKind: 'observeProxmox',
      observeProxmox: model.ObserveProxmox.create({
        endpoint: endpoint.value.trim(),
        username: method.value === 'login' ? username.value : '',
        password: method.value === 'login' ? password.value : '',
        tokenId: method.value === 'token' ? tokenId.value : '',
        tokenSecret: method.value === 'token' ? tokenSecret.value : '',
      }),
    });
    if (reply.oneofKind !== 'observation') throw Error(t('observeHypervisor.unreviewable'));
    preview.value = reply.observation;
    nodeIndex.value = reply.observation.nodes.length === 1 ? 0 : undefined;
    includeName.value = props.currentName === undefined || props.currentName.trim() === '';
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    busy.value = false;
    username.value = '';
    password.value = '';
    tokenId.value = '';
    tokenSecret.value = '';
  }
}
function apply() {
  if (!node.value || selected.value.length > 16) return;
  emit('use', {
    name: includeName.value ? node.value.name : undefined,
    addresses: node.value.addresses.filter((_, i) => selected.value.includes(i)),
  });
  preview.value = undefined;
}
function memory(bytes: bigint) {
  const unit = 1073741824n;
  return `${bytes / unit}.${String(((bytes % unit) * 10n) / unit)} GiB`;
}
function addressLabel(address: model.InitialAddress) {
  const network =
    address.prefixLength === undefined
      ? address.address
      : `${address.address}/${address.prefixLength}`;
  const vlan =
    address.vlanTag === undefined
      ? undefined
      : t('observeHypervisor.vlan', { tag: address.vlanTag });
  return [network, address.interfaceName, vlan].filter(Boolean).join(' · ');
}
</script>

<template>
  <q-card flat bordered tag="section" class="q-my-md" :aria-label="$t('observeHypervisor.region')">
    <q-card-section class="q-gutter-y-md">
      <div class="row items-center justify-between">
        <h3 class="q-ma-none">{{ $t('observeHypervisor.title') }}</h3>
        <q-btn
          outline
          rounded
          no-caps
          color="primary"
          :label="$t(busy ? 'observeHypervisor.observing' : 'observeHypervisor.observe')"
          :disable="busy || !endpoint.trim()"
          @click="observe"
        />
      </div>
      <q-input
        v-model="endpoint"
        outlined
        dense
        :label="$t('observeHypervisor.endpoint')"
        inputmode="url"
        placeholder="https://hypervisor.example:8006"
        autocomplete="off"
        maxlength="2048"
        :disable="busy"
        @keydown.enter.prevent="observe"
      />
      <q-expansion-item :label="$t('observeHypervisor.credentials')" header-class="q-px-none">
        <div class="q-gutter-y-md q-pt-sm">
          <q-select
            v-model="method"
            outlined
            dense
            emit-value
            map-options
            :label="$t('observeHypervisor.authentication')"
            :options="methods"
            :disable="busy"
          />
          <template v-if="method === 'login'">
            <q-input
              v-model="username"
              outlined
              dense
              :label="$t('observeHypervisor.username')"
              placeholder="root"
              :hint="$t('observeHypervisor.usernameHint', { pam: '@pam', pve: '@pve' })"
              autocomplete="off"
              maxlength="1024"
              :disable="busy"
              @keydown.enter.prevent="observe"
            />
            <q-input
              v-model="password"
              outlined
              dense
              type="password"
              :label="$t('observeHypervisor.password')"
              autocomplete="off"
              maxlength="1024"
              :disable="busy"
              @keydown.enter.prevent="observe"
            />
          </template>
          <template v-if="method === 'token'">
            <q-input
              v-model="tokenId"
              outlined
              dense
              :label="$t('observeHypervisor.tokenId')"
              placeholder="user@pve!token"
              autocomplete="off"
              maxlength="1024"
              :disable="busy"
              @keydown.enter.prevent="observe"
            />
            <q-input
              v-model="tokenSecret"
              outlined
              dense
              type="password"
              :label="$t('observeHypervisor.tokenSecret')"
              autocomplete="off"
              maxlength="1024"
              :disable="busy"
              @keydown.enter.prevent="observe"
            />
          </template>
          <p class="text-grey-8">{{ $t('observeHypervisor.credentialsHint') }}</p>
        </div>
      </q-expansion-item>
      <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
        error
      }}</q-banner>
    </q-card-section>
    <template v-if="preview">
      <q-separator />
      <q-card-section class="q-gutter-y-sm">
        <h3 class="q-ma-none">{{ $t('observeHypervisor.review') }}</h3>
        <p>{{ $t('observeHypervisor.version', { version: preview.version }) }}</p>
        <q-select
          v-if="preview.nodes.length > 1"
          v-model="nodeIndex"
          outlined
          dense
          emit-value
          map-options
          :label="$t('observeHypervisor.node')"
          :options="preview.nodes.map((n, value) => ({ value, label: n.name }))"
        />
        <p v-if="!preview.nodes.length">{{ $t('observeHypervisor.noNodes') }}</p>
        <template v-if="node">
          <q-checkbox
            v-model="includeName"
            :label="$t('observeHypervisor.useName', { name: node.name })"
          />
          <p v-if="node.cpuModel || node.memoryBytes !== undefined">
            {{ node.cpuModel
            }}<template v-if="node.memoryBytes !== undefined">
              · {{ memory(node.memoryBytes) }}</template
            >
          </p>
          <p v-if="node.addresses.length > 16" class="text-grey-8">
            {{ $t('observeHypervisor.limit') }}
          </p>
          <div class="column">
            <q-checkbox
              v-for="(address, i) in node.addresses"
              :key="i"
              v-model="selected"
              :val="i"
              :label="addressLabel(address)"
              :disable="!selected.includes(i) && selected.length >= 16"
            />
          </div>
          <p v-for="limitation in node.limitations" :key="limitation" class="text-grey-8">
            {{ limitation }}
          </p>
          <p class="text-grey-8">{{ $t('observeHypervisor.hint') }}</p>
          <q-btn
            outline
            rounded
            no-caps
            color="primary"
            :label="$t('observeHypervisor.use')"
            @click="apply"
          />
        </template>
      </q-card-section>
    </template>
  </q-card>
</template>
