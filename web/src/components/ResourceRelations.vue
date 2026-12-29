<script setup lang="ts">
import {
  display,
  enumLabel,
  key,
  RelationKind,
  type AssetRef,
  type model,
  type Relation,
} from './api';

const props = defineProps<{ detail: model.Detail; writable: boolean }>();
const emit = defineEmits<{
  connect: [];
  open: [target: AssetRef | undefined];
  remove: [relation: Relation];
  next: [];
}>();

const inline = { flat: true, dense: true, noCaps: true, color: 'primary' };
const other = (relation: Relation) =>
  key(relation.from) === key(props.detail.item?.target) ? relation.to : relation.from;
function name(target: AssetRef | undefined) {
  const related = props.detail.related.find((item) => key(item.target) === key(target));
  return (
    display(related?.fields.find((field) => field.name === 'name')) || target?.assetId.slice(-8)
  );
}
const title = (relation: Relation) =>
  `${enumLabel(RelationKind, relation.kind).replaceAll('_', ' ')} · ${name(other(relation))}`;
</script>

<template>
  <section>
    <h3>{{ $t('resourceDetails.relations.title') }}</h3>
    <div v-if="writable">
      <q-btn
        outline
        rounded
        no-caps
        color="primary"
        :label="$t('resourceDetails.relations.connect')"
        @click="emit('connect')"
      />
    </div>
    <p v-if="!detail.relations.length" class="text-grey-8 q-mt-sm">
      {{ $t('resourceDetails.relations.none') }}
    </p>
    <q-list v-else separator :aria-label="$t('resourceDetails.relations.title')">
      <q-item v-for="relation in detail.relations" :key="relation.relationId" class="q-px-none">
        <q-item-section class="items-start text-break">
          <q-btn
            v-bind="inline"
            align="left"
            :label="title(relation)"
            @click="emit('open', other(relation))"
          />
        </q-item-section>
        <q-item-section v-if="writable" side>
          <q-btn
            v-bind="inline"
            :label="$t('resourceDetails.relations.remove')"
            @click="emit('remove', relation)"
          />
        </q-item-section>
      </q-item>
    </q-list>
    <q-btn
      v-if="detail.relationsNext"
      flat
      rounded
      no-caps
      color="primary"
      :label="$t('resourceDetails.relations.next')"
      @click="emit('next')"
    />
  </section>
</template>
