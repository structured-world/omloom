<script setup lang="ts">
import { ref } from 'vue';
import { display, label, type model } from './api';
import { factName } from './equipment-fields';

/** Who the opened resource is and which facts were accepted about it. */
const props = defineProps<{
  item: model.Item;
  name: string;
  definitions: model.Definition[];
  writable: boolean;
  phone: boolean;
  nested: boolean;
}>();
const emit = defineEmits<{ close: []; scope: []; edit: []; explore: [] }>();

const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const heading = ref<HTMLElement>();
/** The name together with the button that closes the card. */
const head = ref<HTMLElement>();
defineExpose({ heading, head });

const fieldName = (id: string) =>
  props.definitions.find((definition) => definition.id === id)?.name ?? factName(id);
</script>

<template>
  <div v-if="phone" class="q-mb-md">
    <q-btn
      v-bind="secondary"
      icon="o_arrow_back"
      :label="$t(nested ? 'resourceDetails.back' : 'resourceDetails.backToInventory')"
      @click="emit('close')"
    />
  </div>
  <div ref="head" class="resource-head row no-wrap items-start">
    <div class="col">
      <div class="text-caption text-grey-8">{{ label(item.kind) }}</div>
      <h2 ref="heading" class="resource-name relative-position" tabindex="-1">
        {{ name || $t('resourceDetails.label') }}
      </h2>
    </div>
    <q-btn
      flat
      round
      dense
      icon="o_close"
      :aria-label="$t('resourceDetails.close')"
      @click="emit('close')"
    />
  </div>
  <div class="row q-gutter-sm q-mb-md">
    <q-btn v-bind="secondary" :label="$t('resourceDetails.scope')" @click="emit('scope')" />
    <q-btn
      v-if="writable"
      v-bind="secondary"
      :label="$t('resourceDetails.edit')"
      @click="emit('edit')"
    />
    <q-btn
      v-if="item.target"
      v-bind="secondary"
      :label="$t('resourceDetails.explore')"
      @click="emit('explore')"
    />
  </div>
  <dl>
    <template v-for="field in item.fields" :key="field.name">
      <dt>{{ fieldName(field.name) }}</dt>
      <dd>{{ display(field) }}</dd>
    </template>
    <dt>{{ $t('resourceDetails.identity') }}</dt>
    <dd class="mono">{{ item.target?.assetId }}</dd>
    <dt>{{ $t('resourceDetails.incarnation') }}</dt>
    <dd class="mono">{{ item.target?.incarnation }}</dd>
    <dt>{{ $t('resourceDetails.revision') }}</dt>
    <dd>{{ item.revision.toString() }}</dd>
  </dl>
</template>
