<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { AssetKind, display, label, type model } from './api';
import { comparable, findingName, unclassified } from './host-finding';
import { useSoftwareFields } from '@/composables/use-software-fields';

const props = defineProps<{
  finding: model.HostFinding;
  report: model.HostReport;
  /** The name of the existing resource chosen for this finding. */
  match?: string | undefined;
  adopting: boolean;
  /** Existing observations are updated, so nothing new is adopted by default. */
  refreshing: boolean;
  /** The chosen source already maps this finding to a permitted resource. */
  mapped: boolean;
  identifiable: boolean;
  scoped: boolean;
  adoptable: boolean;
  disable: boolean;
}>();
const emit = defineEmits<{ find: []; compare: []; scope: []; clear: []; leave: []; adopt: [] }>();
const selected = defineModel<boolean>('selected', { required: true });
const kind = defineModel<AssetKind>('kind', { required: true });
const { t } = useI18n();

const inline = computed(() => ({
  flat: true,
  rounded: true,
  noCaps: true,
  color: 'primary',
  disable: props.disable,
}));
const secondary = computed(() => ({
  outline: true,
  rounded: true,
  noCaps: true,
  color: 'primary',
  disable: props.disable,
}));
const fieldLabels = new Map<string, string>(
  useSoftwareFields()().map((field) => [field.id, field.name]),
);
const fieldsShown = ref(false);

const title = computed(() =>
  t('hostImport.finding.title', {
    kind: unclassified(props.finding)
      ? t('hostImport.finding.executionHost')
      : label(props.finding.kind),
    name: findingName(props.finding),
  }),
);
const parent = computed(() =>
  props.finding.parent === undefined
    ? undefined
    : props.report.findings.find((value) => value.key === props.finding.parent),
);
const binds = computed(() => props.report.binds.filter((bind) => bind.owner === props.finding.key));
const hostKinds = computed(() => [
  { value: AssetKind.UNSPECIFIED, label: t('hostImport.finding.kinds.reuse') },
  { value: AssetKind.DEVICE, label: t('hostImport.finding.kinds.device') },
  { value: AssetKind.VIRTUAL_MACHINE, label: t('hostImport.finding.kinds.virtualMachine') },
]);
const fieldLabel = (name: string) =>
  fieldLabels.get(name) ?? t('hostImport.finding.sourceField', { name });
</script>

<template>
  <q-card flat bordered role="group" :aria-label="title" class="text-break">
    <q-card-section class="q-gutter-y-sm">
      <q-checkbox
        v-model="selected"
        :disable="disable || (refreshing && !mapped && !match)"
        :label="title"
      />
      <p v-if="refreshing && !mapped" class="text-grey-8">
        {{ $t('hostImport.finding.excluded') }}
      </p>
      <template v-if="!refreshing && unclassified(finding) && !match">
        <q-select
          v-model="kind"
          outlined
          dense
          emit-value
          map-options
          :disable="disable"
          :label="$t('hostImport.finding.kind')"
          :options="hostKinds"
        />
        <p class="text-grey-8">{{ $t('hostImport.finding.kindHint') }}</p>
      </template>
      <p v-if="parent" class="text-grey-8">
        {{ $t('hostImport.finding.inside', { name: findingName(parent) }) }}
      </p>
      <p v-if="finding.addresses.length">
        {{ finding.addresses.map((value) => value.address).join(', ') }}
      </p>
      <q-list v-if="binds.length" dense>
        <q-item v-for="(bind, index) in binds" :key="index" class="q-px-none">
          <q-item-section
            >{{ bind.value?.protocol }} {{ bind.value?.family }} {{ bind.value?.bind }}:{{
              bind.value?.port
            }}</q-item-section
          >
        </q-item>
      </q-list>
      <q-expansion-item
        v-model="fieldsShown"
        header-class="q-px-none"
        :label="$t('hostImport.finding.fields', { count: finding.fields.length })"
      >
        <q-list v-if="fieldsShown" dense>
          <q-item v-for="field in finding.fields" :key="field.name" class="q-px-none">
            <q-item-section>
              <q-item-label caption>{{ fieldLabel(field.name) }}</q-item-label>
              <q-item-label>{{ display(field) }}</q-item-label>
            </q-item-section>
          </q-item>
        </q-list>
      </q-expansion-item>
      <p v-if="match">{{ $t('hostImport.finding.match', { name: match }) }}</p>
      <p v-else-if="!refreshing">{{ $t('hostImport.finding.newOrMapped') }}</p>
      <template v-if="identifiable">
        <div class="row q-gutter-sm">
          <q-btn v-bind="secondary" :label="$t('hostImport.finding.find')" @click="emit('find')" />
          <q-btn
            v-if="comparable(finding)"
            v-bind="secondary"
            :label="$t('hostImport.finding.compare')"
            @click="emit('compare')"
          />
          <q-btn
            v-if="scoped"
            v-bind="secondary"
            :label="$t('hostImport.finding.scope')"
            @click="emit('scope')"
          />
          <q-btn
            v-if="adoptable"
            v-bind="secondary"
            :label="$t('hostImport.finding.adopt')"
            @click="emit('adopt')"
          />
          <q-btn
            v-if="match"
            v-bind="inline"
            :label="$t('hostImport.finding.clear')"
            @click="emit('clear')"
          />
          <q-btn v-bind="inline" :label="$t('hostImport.finding.leave')" @click="emit('leave')" />
        </div>
        <p v-if="adopting">{{ $t('hostImport.finding.adopting') }}</p>
      </template>
      <slot />
    </q-card-section>
  </q-card>
</template>
