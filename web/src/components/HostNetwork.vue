<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { enumLabel, model, key, type AssetRef } from './api';

const props = defineProps<{ evidence: model.HostNetworkView }>();
const emit = defineEmits<{ open: [target: AssetRef | undefined] }>();
const { t } = useI18n();

type Section = 'endpoints' | 'routes' | 'firewall';
/** Every cell is text; an endpoint also leads to its service. */
type Row = { id: number; service?: AssetRef | undefined; cells: Record<string, string> };

const COLUMNS: Record<Section, readonly string[]> = {
  endpoints: ['service', 'transport', 'bind', 'observed'],
  routes: ['destination', 'gateway', 'interface', 'flags', 'observed'],
  firewall: ['subject', 'action', 'observed'],
};
/** Below this width of the panel a row reads better as a card. */
const TABLE_WIDTH = 600;
const PAGE = 20;

const section = ref<Section>('endpoints');
const term = ref('');
const narrow = ref(false);
const coverage = computed(() => props.evidence.coverage);

const time = (at: bigint) => new Date(Number(at)).toLocaleString();
const serviceNames = computed(
  () => new Map(props.evidence.services.map((service) => [key(service.target), service.name])),
);
function bindText(bind: model.SocketBind) {
  const scope =
    bind.bind === '*'
      ? t('hostNetwork.everyAddress')
      : t('hostNetwork.addressScope', {
          stability: enumLabel(model.AddressStability, bind.addressStability),
          state: enumLabel(model.AddressState, bind.addressState),
        });
  return t('hostNetwork.bind', {
    address: `${bind.bind.includes(':') ? `[${bind.bind}]` : bind.bind}:${bind.port}`,
    scope,
  });
}
const rows = computed(() => {
  const found: Record<Section, Row[]> = { endpoints: [], routes: [], firewall: [] };
  props.evidence.observations.forEach(({ value, observedAt }, id) => {
    const observed = time(observedAt);
    if (value.oneofKind === 'socket') {
      const { service, protocol, family } = value.socket;
      found.endpoints.push({
        id,
        service,
        cells: {
          service: serviceNames.value.get(key(service)) ?? '',
          transport: `${protocol.toUpperCase()} / ${family}`,
          bind: bindText(value.socket),
          observed,
        },
      });
    } else if (value.oneofKind === 'route') {
      const { destination, gateway, flags, family, linkLayer } = value.route;
      found.routes.push({
        id,
        cells: {
          destination: linkLayer ? t('hostNetwork.routes.linkLayer', { destination }) : destination,
          gateway,
          interface: value.route.interface,
          flags: `${flags} / ${family}`,
          observed,
        },
      });
    } else if (value.oneofKind === 'rule') {
      found.firewall.push({
        id,
        cells: { subject: value.rule.subject, action: value.rule.action, observed },
      });
    }
  });
  return found;
});
const columns = computed(() =>
  COLUMNS[section.value].map((name) => ({
    name,
    label: t(`hostNetwork.columns.${name}`),
    field: (row: Row) => row.cells[name],
    align: 'left' as const,
  })),
);

const sections = computed(() => {
  const collected: Section[] = [
    'endpoints',
    ...(coverage.value?.routeCoverage ? ['routes' as const] : []),
    ...(coverage.value?.applicationCoverage ? ['firewall' as const] : []),
  ];
  return collected.map((value) => ({
    value,
    label: t(`hostNetwork.sections.${value}`, { count: rows.value[value].length }),
  }));
});
function policy(kind: model.FirewallSetting_Kind) {
  for (const { value, observedAt } of props.evidence.observations) {
    if (value.oneofKind === 'policy' && value.policy.kind === kind)
      return t(
        value.policy.enabled ? 'hostNetwork.firewall.enabled' : 'hostNetwork.firewall.disabled',
        { time: time(observedAt) },
      );
  }
  return t('hostNetwork.firewall.unknown');
}
const pageRange = (first: number, last: number, total: number) =>
  t('hostNetwork.range', { first, last, total });
</script>

<template>
  <section
    v-if="coverage"
    class="relative-position q-gutter-y-sm"
    :aria-label="$t('hostNetwork.title')"
  >
    <q-resize-observer
      @resize="
        ({ width }) => {
          narrow = width < TABLE_WIDTH;
        }
      "
    />
    <h3>{{ $t('hostNetwork.title') }}</h3>
    <p v-if="evidence.bindingUnresolved" class="text-grey-8">{{ $t('hostNetwork.unresolved') }}</p>
    <p class="text-grey-8">
      {{ $t('hostNetwork.coverage', { source: coverage.source, time: time(coverage.observedAt) }) }}
    </p>
    <div class="row q-gutter-sm">
      <q-btn
        v-for="{ value, label } in sections"
        :key="value"
        rounded
        no-caps
        color="primary"
        :outline="section !== value"
        :unelevated="section === value"
        :aria-pressed="section === value"
        :label="label"
        @click="section = value"
      />
    </div>
    <template v-if="section === 'endpoints'">
      <p class="text-grey-8">{{ coverage.socketCoverage }}</p>
      <p class="text-grey-8">{{ $t('hostNetwork.endpoints.omitted') }}</p>
      <p>{{ $t('hostNetwork.endpoints.meaning') }}</p>
    </template>
    <p v-else-if="section === 'routes'" class="text-grey-8">
      {{ $t('hostNetwork.routes.meaning', { coverage: coverage.routeCoverage }) }}
    </p>
    <template v-else>
      <p>
        {{
          $t('hostNetwork.firewall.application', {
            enabled: policy(model.FirewallSetting_Kind.ENABLED),
            blockAll: policy(model.FirewallSetting_Kind.BLOCK_ALL),
          })
        }}
      </p>
      <p>
        {{
          $t('hostNetwork.firewall.signed', {
            builtin: policy(model.FirewallSetting_Kind.ALLOW_BUILTIN_SIGNED),
            downloaded: policy(model.FirewallSetting_Kind.ALLOW_DOWNLOADED_SIGNED),
          })
        }}
      </p>
      <p class="text-grey-8">
        {{ $t('hostNetwork.firewall.policy', { coverage: coverage.applicationCoverage }) }}
      </p>
      <p>
        {{ $t('hostNetwork.firewall.packetFilter', { coverage: coverage.packetFilterCoverage }) }}
      </p>
      <p class="text-grey-8">{{ $t('hostNetwork.firewall.meaning') }}</p>
    </template>
    <q-input
      v-model="term"
      outlined
      dense
      type="search"
      :label="$t('hostNetwork.filter')"
      :placeholder="$t('hostNetwork.filterHint')"
    />
    <q-table
      :key="section"
      flat
      wrap-cells
      row-key="id"
      :grid="narrow"
      :rows="rows[section]"
      :columns="columns"
      :filter="term"
      :pagination="{ rowsPerPage: PAGE }"
      :rows-per-page-options="[PAGE]"
      :pagination-label="pageRange"
      :no-data-label="$t('hostNetwork.empty')"
      :no-results-label="$t('hostNetwork.empty')"
    >
      <template #body-cell-service="cell">
        <q-td :props="cell">
          <q-btn
            flat
            dense
            no-caps
            align="left"
            color="primary"
            :label="cell.value"
            @click="emit('open', cell.row.service)"
          />
        </q-td>
      </template>
      <template #item="{ cols, row }">
        <div class="col-12">
          <q-list dense class="q-py-sm">
            <q-item v-for="col in cols" :key="col.name">
              <q-item-section class="text-break">
                <q-item-label caption>{{ col.label }}</q-item-label>
                <q-btn
                  v-if="col.name === 'service'"
                  flat
                  dense
                  no-caps
                  align="left"
                  color="primary"
                  class="self-start"
                  :label="col.value"
                  @click="emit('open', row.service)"
                />
                <q-item-label v-else>{{ col.value }}</q-item-label>
              </q-item-section>
            </q-item>
          </q-list>
          <q-separator />
        </div>
      </template>
    </q-table>
  </section>
</template>
