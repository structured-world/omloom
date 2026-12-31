<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { resourceName, type model } from './api';
import { isAddressed, isExecuted } from './resource-place';
import { useResourceContext } from '@/composables/use-resource-context';

const props = defineProps<{
  item: model.Item;
  context: model.ItemContext | undefined;
  /** Where it is, in as many words as tell it from the others. */
  place: string;
  /** What a person who hears the list needs beside the name, when another row has it too. */
  distinction: string;
  /** What a person who sees the list needs beside the name, when another row looks the same. */
  mark?: string | undefined;
  /** Whether container changes wait for clarification; undefined offers no check. */
  recreation?: 'changed' | 'unchecked' | undefined;
}>();
const emit = defineEmits<{ open: []; owner: [party: model.PartyRef]; recreation: [] }>();
const { addresses, ownerCaption } = useResourceContext();

const { t } = useI18n();

const name = computed(() => resourceName(props.item, props.context?.prefixCidr));
const title = computed(() => name.value || t('workspace.table.unnamed'));
const addressed = computed(() => isAddressed(props.item.kind));
const executed = computed(() => isExecuted(props.item.kind));
const party = computed(() => props.context?.responsibility?.party);
</script>

<template>
  <div class="inventory-resource column items-start">
    <div v-if="addressed" class="resource-address">{{ addresses(item, context) }}</div>
    <small v-if="addressed" class="resource-owner">{{
      place || $t('workspace.resource.ownerUnknown')
    }}</small>
    <template v-if="executed">
      <small class="resource-owner">{{ place || $t('workspace.resource.contextUnknown') }}</small>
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
      :label="title"
      :aria-label="distinction ? `${title}, ${distinction}` : undefined"
      :title="context?.prefixCidr"
      @click="emit('open')"
    />
    <small v-if="mark" class="resource-owner">{{ mark }}</small>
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
