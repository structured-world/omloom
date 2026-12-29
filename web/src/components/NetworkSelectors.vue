<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { identityName, key, type AssetRef, type model } from './api';

const props = defineProps<{
  sites: AssetRef[];
  unknownSite: boolean;
  /** One page of the sites that can be chosen. */
  siteOptions: model.Item[];
  hasPreviousSites: boolean;
  hasNextSites: boolean;
  siteError: string;
  project: string;
  hasRoots: boolean;
  projects: model.SavedView[];
  topology: boolean;
}>();
const emit = defineEmits<{
  site: [value: string];
  removeSite: [target: AssetRef];
  firstSites: [];
  nextSites: [];
  retrySites: [];
  project: [id: string];
  topology: [shown: boolean];
}>();
const { t } = useI18n();

const chosen = computed(() => new Set(props.sites.map(key)));
const siteNames = computed(
  () => new Map(props.siteOptions.map((site) => [key(site.target), identityName(site)])),
);
const siteChoices = computed(() => [
  { value: '', label: t('workspace.network.allSites') },
  { value: 'unknown', label: t('workspace.network.unknownSite') },
  ...(props.sites.length
    ? [
        {
          value: 'selected',
          label: t('workspace.network.selectedSites', { count: props.sites.length }),
          disable: true,
        },
      ]
    : []),
  ...props.siteOptions
    .filter((site) => !chosen.value.has(key(site.target)))
    .map((site) => ({ value: key(site.target), label: identityName(site) })),
]);
const siteValue = computed(() =>
  props.unknownSite ? 'unknown' : props.sites.length ? 'selected' : '',
);
const projectChoices = computed(() => [
  { value: '', label: t('workspace.network.allResources') },
  ...(props.hasRoots && !props.project
    ? [{ value: 'explicit', label: t('workspace.network.selectedResources'), disable: true }]
    : []),
  ...props.projects.map((view) => ({ value: view.id, label: view.name })),
]);
const projectValue = computed(() => props.project || (props.hasRoots ? 'explicit' : ''));
const presentations = computed(() => [
  { value: true, label: t('workspace.network.topology') },
  { value: false, label: t('workspace.network.table') },
]);
function siteName(site: AssetRef) {
  return siteNames.value.get(key(site)) || t('workspace.network.selectedSite');
}
</script>

<template>
  <div class="network-selectors row items-center q-col-gutter-sm q-pa-sm">
    <div class="col-12 col-sm-auto">
      <q-select
        class="network-choice"
        outlined
        dense
        emit-value
        map-options
        :label="$t('workspace.network.site')"
        :model-value="siteValue"
        :options="siteChoices"
        @update:model-value="emit('site', $event)"
      />
    </div>
    <div v-for="site in sites" :key="key(site)">
      <q-btn
        outline
        rounded
        no-caps
        icon-right="o_close"
        :label="siteName(site)"
        :aria-label="$t('workspace.network.removeSite', { name: siteName(site) })"
        @click="emit('removeSite', site)"
      />
    </div>
    <div v-if="hasPreviousSites">
      <q-btn
        flat
        rounded
        no-caps
        color="primary"
        :label="$t('workspace.network.firstSites')"
        @click="emit('firstSites')"
      />
    </div>
    <div v-if="hasNextSites">
      <q-btn
        flat
        rounded
        no-caps
        color="primary"
        :label="$t('workspace.network.moreSites')"
        @click="emit('nextSites')"
      />
    </div>
    <div v-if="siteError" role="alert">
      {{ siteError }}
      <q-btn
        flat
        rounded
        no-caps
        color="primary"
        :label="$t('workspace.network.retrySites')"
        @click="emit('retrySites')"
      />
    </div>
    <div class="col-12 col-sm-auto">
      <q-select
        class="network-choice"
        outlined
        dense
        emit-value
        map-options
        :label="$t('workspace.network.project')"
        :model-value="projectValue"
        :options="projectChoices"
        @update:model-value="emit('project', $event)"
      />
    </div>
    <q-space />
    <div>
      <q-btn-toggle
        rounded
        unelevated
        no-caps
        toggle-color="primary"
        color="white"
        text-color="primary"
        class="network-presentation"
        role="group"
        :aria-label="$t('workspace.network.presentation')"
        :model-value="topology"
        :options="presentations"
        @update:model-value="emit('topology', $event)"
      />
    </div>
  </div>
</template>
