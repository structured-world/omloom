<script setup lang="ts">
import { model } from './api';

export type AddressErrors = { address?: string | undefined; vlanTag?: string | undefined };

defineProps<{ errors: (row: model.InitialAddress) => AddressErrors }>();
const emit = defineEmits<{ edited: [row: model.InitialAddress] }>();
const addresses = defineModel<model.InitialAddress[]>({ required: true });

function editVlan(row: model.InitialAddress, value: string | number | null) {
  if (value === '' || value === null) delete row.vlanTag;
  else row.vlanTag = Number(value);
  emit('edited', row);
}
function addressValue(row: model.InitialAddress) {
  return row.prefixLength === undefined ? row.address : `${row.address}/${row.prefixLength}`;
}
function editAddress(row: model.InitialAddress, value: string | number | null) {
  row.address = String(value ?? '');
  delete row.prefixLength;
  emit('edited', row);
}
</script>

<template>
  <section class="q-my-md" :aria-label="$t('assetEditor.addresses.region')">
    <div class="row items-center justify-between q-mb-sm">
      <h3 class="q-ma-none">{{ $t('assetEditor.addresses.title') }}</h3>
      <q-btn
        outline
        rounded
        no-caps
        color="primary"
        icon="add"
        :label="$t('assetEditor.addresses.add')"
        :disable="addresses.length >= 16"
        @click="addresses.push(model.InitialAddress.create())"
      />
    </div>
    <div
      v-for="(row, index) in addresses"
      :key="index"
      class="row no-wrap items-start q-gutter-x-sm"
    >
      <q-input
        class="col"
        outlined
        dense
        stack-label
        :model-value="addressValue(row)"
        :label="$t('assetEditor.addresses.address', { number: index + 1 })"
        :placeholder="$t('assetEditor.addresses.addressPlaceholder')"
        :hint="
          row.interfaceName
            ? $t('assetEditor.addresses.interface', { name: row.interfaceName })
            : undefined
        "
        maxlength="128"
        autocomplete="off"
        :error="!!errors(row).address"
        :error-message="errors(row).address"
        @update:model-value="editAddress(row, $event)"
      />
      <q-input
        class="col-4 col-sm-3"
        outlined
        dense
        stack-label
        type="number"
        min="1"
        max="4094"
        step="1"
        :model-value="row.vlanTag"
        :label="$t('assetEditor.addresses.vlan', { number: index + 1 })"
        :placeholder="$t('assetEditor.addresses.unknown')"
        :error="!!errors(row).vlanTag"
        :error-message="errors(row).vlanTag"
        @update:model-value="editVlan(row, $event)"
      />
      <q-btn
        flat
        round
        icon="close"
        :aria-label="$t('assetEditor.addresses.remove', { number: index + 1 })"
        @click="addresses.splice(index, 1)"
      />
    </div>
    <p class="text-grey-8">{{ $t('assetEditor.addresses.hint') }}</p>
  </section>
</template>
