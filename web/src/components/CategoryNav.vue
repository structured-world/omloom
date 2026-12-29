<script setup lang="ts">
import { computed } from 'vue';
import { model, AssetKind as K } from './api';

const props = defineProps<{ view: model.View; kinds: number[] }>();
const emit = defineEmits<{ select: [kinds: number[]] }>();
const categories: Record<model.View, { name: string; kinds: number[] }[]> = {
  [model.View.OVERVIEW]: [],
  [model.View.HARDWARE]: [
    { name: 'devices', kinds: [K.DEVICE] },
    { name: 'locations', kinds: [K.SITE, K.LOCATION] },
    { name: 'racks', kinds: [K.RACK] },
    { name: 'physicalPorts', kinds: [K.PORT] },
    { name: 'cables', kinds: [K.CABLE] },
    { name: 'powerFeeds', kinds: [K.POWER_FEED] },
  ],
  [model.View.NETWORK]: [
    { name: 'interfaces', kinds: [K.INTERFACE, K.LAG] },
    { name: 'addressSpaces', kinds: [K.ADDRESS_SPACE] },
    { name: 'prefixes', kinds: [K.PREFIX] },
    { name: 'allocated', kinds: [K.IP_ADDRESS] },
    { name: 'known', kinds: [K.ADDRESS_REFERENCE] },
    { name: 'vrfs', kinds: [K.VRF] },
    { name: 'segments', kinds: [K.VLAN, K.L2_DOMAIN] },
    { name: 'groups', kinds: [K.ADDRESS_GROUP] },
    { name: 'ports', kinds: [K.PORT, K.CABLE] },
  ],
  [model.View.VIRTUALIZATION]: [
    { name: 'machines', kinds: [K.VIRTUAL_MACHINE] },
    { name: 'hypervisors', kinds: [K.SOFTWARE_INSTALLATION] },
    { name: 'clusters', kinds: [K.CLUSTER] },
  ],
  [model.View.SERVICES]: [
    { name: 'services', kinds: [K.SERVICE] },
    { name: 'installations', kinds: [K.SOFTWARE_INSTALLATION] },
    { name: 'products', kinds: [K.SOFTWARE_PRODUCT] },
    { name: 'releases', kinds: [K.SOFTWARE_RELEASE] },
    { name: 'workloads', kinds: [K.WORKLOAD] },
    { name: 'containers', kinds: [K.CONTAINER] },
    { name: 'storage', kinds: [K.STORAGE] },
    { name: 'domains', kinds: [K.DOMAIN] },
    { name: 'accounts', kinds: [K.PROVIDER_ACCOUNT] },
  ],
};
const items = computed(() => categories[props.view]);
function selected(kinds: number[]) {
  return kinds.length === props.kinds.length && kinds.every((kind) => props.kinds.includes(kind));
}
</script>

<template>
  <nav
    v-if="items.length"
    class="category-nav row q-gutter-sm q-mb-md"
    :aria-label="$t('workspace.categories.label')"
  >
    <q-btn
      outline
      rounded
      no-caps
      no-wrap
      color="primary"
      class="col-auto"
      :label="$t('workspace.categories.all')"
      :aria-pressed="!kinds.length"
      @click="emit('select', [])"
    />
    <q-btn
      v-for="category in items"
      :key="category.name"
      outline
      rounded
      no-caps
      no-wrap
      color="primary"
      class="col-auto"
      :label="$t(`workspace.categories.${category.name}`)"
      :aria-pressed="selected(category.kinds)"
      @click="emit('select', category.kinds)"
    />
  </nav>
</template>
