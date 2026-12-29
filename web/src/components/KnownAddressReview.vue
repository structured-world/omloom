<script setup lang="ts">
import { computed } from 'vue';
import { display, enumLabel, model } from './api';

/** What will be recorded about an address, before the person accepts it. */
const props = defineProps<{
  review: model.AddressReview;
  address: model.Address;
  fieldName: (id: string) => string;
}>();
const emit = defineEmits<{ back: [] }>();

const ADDRESS_BITS = 32;
/** From this length on an IPv4 prefix has no directed broadcast (RFC 3021 2.1). */
const POINT_TO_POINT = 31;

const ipv6 = computed(() => props.review.address?.includes(':') ?? false);
const broadcast = computed(() => {
  const { address, prefixLength } = props.review;
  if (!address || ipv6.value || prefixLength === undefined || prefixLength >= POINT_TO_POINT)
    return undefined;
  const value = address
    .split('.')
    .map(Number)
    .reduce((ip, octet) => ip * 256 + octet, 0);
  const hosts = 2 ** (ADDRESS_BITS - prefixLength);
  const last = Math.floor(value / hosts) * hosts + hosts - 1;
  return [24, 16, 8, 0].map((shift) => Math.floor(last / 2 ** shift) % 256).join('.');
});
</script>

<template>
  <section :aria-label="$t('assetEditor.review.title')">
    <h3>{{ $t('assetEditor.review.title') }}</h3>
    <dl>
      <dt>{{ $t('assetEditor.review.address') }}</dt>
      <dd>{{ review.address }}</dd>
      <dt>{{ $t('assetEditor.review.mask') }}</dt>
      <dd>
        {{
          address.clearPrefixLength
            ? $t('assetEditor.modes.clear')
            : review.prefixLength === undefined
              ? $t('assetEditor.unknown')
              : `/${review.prefixLength}`
        }}
      </dd>
      <template v-if="address.meaning !== undefined">
        <dt>{{ $t('fields.meaning') }}</dt>
        <dd>{{ enumLabel(model.AddressMeaning, address.meaning).replaceAll('_', ' ') }}</dd>
      </template>
      <template v-if="review.zone || address.clearZone">
        <dt>{{ $t('assetEditor.review.zone') }}</dt>
        <dd>{{ address.clearZone ? $t('assetEditor.modes.clear') : review.zone }}</dd>
      </template>
      <template v-if="review.prefixCidr">
        <dt>
          {{
            $t(address.createPrefix ? 'assetEditor.review.newPrefix' : 'assetEditor.review.prefix')
          }}
        </dt>
        <dd>{{ review.prefixCidr }}</dd>
      </template>
      <template v-if="address.clearPrefix">
        <dt>{{ $t('assetEditor.review.relationship') }}</dt>
        <dd>{{ $t('assetEditor.review.removeRelationship') }}</dd>
      </template>
      <template v-if="review.broadcast || address.clearBroadcast">
        <dt>{{ $t('fields.broadcast') }}</dt>
        <dd>{{ address.clearBroadcast ? $t('assetEditor.modes.clear') : review.broadcast }}</dd>
      </template>
      <template v-for="change in address.changes" :key="change.name">
        <dt>{{ fieldName(change.name) }}</dt>
        <dd>{{ display(change) }}</dd>
      </template>
    </dl>
    <p>{{ $t('assetEditor.review.noEffect') }}</p>
    <p v-if="address.clearBroadcast">{{ $t('assetEditor.review.broadcastCleared') }}</p>
    <p v-if="address.clearPrefix">{{ $t('assetEditor.review.prefixRemains') }}</p>
    <p v-if="address.prefix" class="text-grey-8 text-break">
      {{
        $t('assetEditor.review.prefixReference', {
          id: address.prefix.assetId,
          incarnation: address.prefix.incarnation,
        })
      }}
    </p>
    <p v-if="address.createPrefix && address.prefixName" class="text-grey-8 text-break">
      {{ $t('assetEditor.review.prefixName', { name: address.prefixName }) }}
    </p>
    <p v-if="broadcast" class="text-grey-8">
      {{ $t('assetEditor.review.calculated', { broadcast }) }}
    </p>
    <p v-else-if="ipv6" class="text-grey-8">{{ $t('assetEditor.review.ipv6') }}</p>
    <p v-else-if="review.prefixLength !== undefined" class="text-grey-8">
      {{ $t('assetEditor.review.pointToPoint') }}
    </p>
    <q-btn
      outline
      rounded
      no-caps
      color="primary"
      :label="$t('assetEditor.backToInput')"
      @click="emit('back')"
    />
  </section>
</template>
