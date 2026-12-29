<script setup lang="ts">
import { computed } from 'vue';
import { AssetKind as K, display, key, type AssetRef, type model } from './api';

/** Who shares an address, a prefix, a VLAN or a group of addresses. */
const props = defineProps<{ detail: model.Detail; kind: K; writable: boolean }>();
const emit = defineEmits<{
  review: [];
  assign: [];
  remove: [participant: model.Participant];
  open: [target: AssetRef | undefined];
}>();

const inline = { flat: true, dense: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const assignable = computed(
  () => props.writable && [K.IP_ADDRESS, K.ADDRESS_GROUP].includes(props.kind),
);
const groupName = (group: model.Item) =>
  [
    display(group.fields.find((field) => field.name === 'name')),
    group.target?.assetId.slice(-8),
  ].join(' · ');
</script>

<template>
  <section>
    <h3>
      {{
        $t(
          kind === K.PREFIX
            ? 'resourceDetails.address.prefix'
            : 'resourceDetails.address.allocation',
        )
      }}
    </h3>
    <div v-if="writable" class="row q-gutter-sm q-mb-sm">
      <q-btn
        v-bind="secondary"
        :label="$t('resourceDetails.address.review')"
        @click="emit('review')"
      />
      <q-btn
        v-if="assignable"
        v-bind="secondary"
        :label="$t('resourceDetails.address.assign')"
        @click="emit('assign')"
      />
    </div>
    <p v-if="detail.group" class="text-break">
      {{ $t('resourceDetails.address.group') }}
      <q-btn
        v-bind="inline"
        :label="groupName(detail.group)"
        @click="emit('open', detail.group.target)"
      />
    </p>
    <p v-if="!detail.participantsComplete" class="text-grey-8">
      {{ $t('resourceDetails.address.restricted') }}
    </p>
    <q-list v-if="detail.participants.length" separator>
      <q-item
        v-for="participant in detail.participants"
        :key="key(participant.interface)"
        class="q-px-none"
      >
        <q-item-section class="items-start">
          <q-btn
            v-bind="inline"
            :label="
              $t('resourceDetails.address.interface', {
                id: participant.interface?.assetId.slice(-8),
              })
            "
            @click="emit('open', participant.interface)"
          />
          <q-item-label v-if="participant.priority !== undefined" caption>{{
            $t('resourceDetails.address.priority', { priority: participant.priority })
          }}</q-item-label>
        </q-item-section>
        <q-item-section v-if="writable" side>
          <q-btn
            v-bind="inline"
            :label="$t('resourceDetails.address.remove')"
            @click="emit('remove', participant)"
          />
        </q-item-section>
      </q-item>
    </q-list>
  </section>
</template>
