<script setup lang="ts">
import { computed } from 'vue';
import { AssetKind as K, resourceName, type model } from './api';
import { useResourceContext } from '@/composables/use-resource-context';

const props = defineProps<{
  item: model.Item;
  context: model.ItemContext | undefined;
  /** Whether container changes wait for clarification; undefined offers no check. */
  recreation?: 'changed' | 'unchecked' | undefined;
}>();
const emit = defineEmits<{ open: []; owner: [party: model.PartyRef]; recreation: [] }>();
const { addresses, contextPath, ownerCaption } = useResourceContext();

const name = computed(() => resourceName(props.item, props.context?.prefixCidr));
const addressed = computed(() => [K.SERVICE, K.INTERFACE].includes(props.item.kind));
const executed = computed(() => [K.WORKLOAD, K.CONTAINER].includes(props.item.kind));
const party = computed(() => props.context?.responsibility?.party);
const path = computed(() => contextPath(props.context));
</script>

<template>
  <div class="inventory-resource column items-start">
    <div v-if="addressed" class="resource-address">{{ addresses(item, context) }}</div>
    <small v-if="addressed" class="resource-owner">{{
      path || $t('workspace.resource.ownerUnknown')
    }}</small>
    <template v-if="executed">
      <small class="resource-owner">{{ path || $t('workspace.resource.contextUnknown') }}</small>
      <q-btn
        v-if="party"
        flat
        dense
        no-caps
        align="left"
        class="resource-action"
        color="primary"
        :label="$t('workspace.resource.claimedOwner', { name: ownerCaption(context) })"
        :aria-label="$t('workspace.resource.showOwned', { name: party.name })"
        @click="emit('owner', party)"
      />
      <small v-else class="resource-owner">{{ ownerCaption(context) }}</small>
    </template>
    <q-btn
      flat
      dense
      no-caps
      align="left"
      class="resource-action resource-link"
      color="primary"
      :label="name || $t('workspace.table.unnamed')"
      :title="context?.prefixCidr"
      @click="emit('open')"
    />
    <q-btn
      v-if="recreation"
      flat
      dense
      no-caps
      align="left"
      class="resource-action"
      color="primary"
      :label="
        $t(recreation === 'changed' ? 'workspace.resource.changes' : 'workspace.resource.check')
      "
      :aria-label="
        $t(
          recreation === 'changed'
            ? 'workspace.resource.changesFor'
            : 'workspace.resource.checkFor',
          { name },
        )
      "
      @click="emit('recreation')"
    />
  </div>
</template>
