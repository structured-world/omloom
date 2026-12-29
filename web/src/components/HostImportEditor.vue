<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import AddressDelta from './AddressDelta.vue';
import HostFindingCard from './HostFindingCard.vue';
import HostFindingMatch from './HostFindingMatch.vue';
import { AssetKind, call, display, input, model, requestMessage, type AssetRef } from './api';
import { factName } from './equipment-fields';
import { HOST_KINDS, unclassified } from './host-finding';
import { readHostReport } from './host-report';
import { useRules } from '@/composables/use-rules';
import { useSoftwareFields } from '@/composables/use-software-fields';
import { provenNotCommitted } from '@/services/mutation-outcome';
import { present } from '@/services/present';
import { useLiveInventoryStore } from '@/stores/live-inventory';

const props = defineProps<{ working: model.WorkingContext; host?: model.Item }>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();
const inventory = useLiveInventoryStore();
const rules = useRules();

const MAX_REPORT_BYTES = 262_144;
/** Codes of an unreadable file that have their own words. */
const FILE_PROBLEMS: Record<string, string> = { Limit: 'limit', UnsupportedReport: 'unsupported' };
const primary = { unelevated: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const fieldLabels = new Map<string, string>(
  useSoftwareFields()().map((field) => [field.id, field.name]),
);

// Navigation under this dialog must not change what is being reviewed.
const working = model.WorkingContext.create(props.working);
const manual = ref(false);
const refreshing = computed(() => !!props.host && !manual.value);

const file = ref<File | null>(null);
const report = ref<model.HostReport>();
const source = ref('');
const sources = ref<model.HostSource[]>([]);
const sourceRef = ref('');
const confirmed = ref(false);

type Match = { target: AssetRef; name: string; basis?: bigint | undefined };
const selected = ref<string[]>([]);
const matches = ref(new Map<string, Match>());
const adopting = ref(new Set<string>());
const matching = ref<{ finding: string; compare: boolean; attempt: number }>();
const hostKind = ref(AssetKind.UNSPECIFIED);
const networkParts = ref<model.HostNetworkPart[]>([]);

const preview = ref<model.Preview>();
const revision = ref<bigint>();
const busy = ref(false);
/** An acceptance whose outcome is unknown can only be repeated as it was sent. */
const pending = ref(false);
const error = ref('');

const locked = computed(() => busy.value || pending.value);
const control = computed(() => ({ outlined: true, dense: true, disable: locked.value }));
const anonymous = computed(() => !!report.value && !report.value.sourceBasis);
const undecided = computed(
  () =>
    anonymous.value &&
    selected.value.some((finding) => !matches.value.has(finding) && !adopting.value.has(finding)),
);
const preparable = computed(
  () =>
    !locked.value &&
    !undecided.value &&
    !!selected.value.length &&
    (!refreshing.value || (!!sourceRef.value && confirmed.value)),
);
const chosenSource = computed(() =>
  sources.value.find((value) => value.reference === sourceRef.value),
);
const mapped = computed(() => new Set(chosenSource.value?.matches.map((value) => value.key)));
const sourceOptions = computed(() =>
  sources.value.map((value) => ({ value: value.reference, label: value.label })),
);
const custody = computed(() =>
  refreshing.value && anonymous.value && props.host?.target
    ? { host: props.host.target, sourceRef: sourceRef.value }
    : undefined,
);
const scope = computed(
  () => working.focus ?? (working.roots.length === 1 ? working.roots[0] : undefined),
);
const unattributed = computed(() => report.value?.binds.filter((bind) => !bind.owner) ?? []);
const networkOptions = computed(() => {
  const network = report.value?.network;
  if (!network) return [];
  return [
    { value: model.HostNetworkPart.SOCKETS, label: t('hostImport.network.sockets') },
    {
      value: model.HostNetworkPart.ROUTES,
      label: t('hostImport.network.routes', { count: network.routes.length }),
    },
    {
      value: model.HostNetworkPart.APPLICATION_FIREWALL,
      label: t('hostImport.network.firewall', { count: network.rules.length }),
    },
  ];
});
const observedAt = computed(() => new Date(Number(report.value?.observedAt)).toISOString());

let reading = 0;
let scopeRead = 0;
let attempts = 0;
onBeforeUnmount(() => {
  reading++;
  scopeRead++;
});

function endMatching() {
  scopeRead++;
  matching.value = undefined;
}
function chooseSource() {
  endMatching();
  selected.value = [...mapped.value];
  matches.value = new Map(
    chosenSource.value?.matches.flatMap(({ key, target }) =>
      target
        ? [[key, { target, name: t('hostImport.existing', { id: target.assetId.slice(-8) }) }]]
        : [],
    ),
  );
  confirmed.value = false;
}
function forget() {
  endMatching();
  report.value = undefined;
  revision.value = undefined;
  preview.value = undefined;
  selected.value = [];
  matches.value = new Map();
  adopting.value = new Set();
  networkParts.value = [];
  hostKind.value = AssetKind.UNSPECIFIED;
  sources.value = [];
  sourceRef.value = '';
  confirmed.value = false;
  error.value = '';
}
function fileProblem(failure: unknown): string {
  const code = failure instanceof Error ? failure.message : '';
  return t(`hostImport.errors.file.${FILE_PROBLEMS[code] ?? 'unreadable'}`);
}
async function readFile(chosen: File | null) {
  const current = ++reading;
  forget();
  if (!chosen) return;
  let content: model.HostReport;
  try {
    content = readHostReport(new Uint8Array(await chosen.arrayBuffer()));
  } catch (failure) {
    if (current === reading) error.value = fileProblem(failure);
    return;
  }
  if (current !== reading) return;
  report.value = content;
  if (refreshing.value && props.host?.target)
    await readSources(props.host.target, content, current);
}
async function readSources(host: AssetRef, content: model.HostReport, current: number) {
  try {
    const response = await call(
      {
        oneofKind: 'hostSources',
        hostSources: model.HostSources.create({ host, report: content }),
      },
      working,
    );
    if (current !== reading) return;
    if (response.oneofKind !== 'hostSourceOptions') throw Error(t('hostImport.errors.sources'));
    sources.value = response.hostSourceOptions.sources;
    if (sources.value.length !== 1) return;
    sourceRef.value = sources.value[0]!.reference;
    chooseSource();
  } catch (failure) {
    if (current === reading) error.value = requestMessage(failure);
  }
}
function matchManually() {
  manual.value = true;
  selected.value = [];
  matches.value = new Map();
  sourceRef.value = '';
  confirmed.value = false;
}

function select(finding: string, chosen: boolean) {
  selected.value = chosen
    ? [...selected.value, finding]
    : selected.value.filter((value) => value !== finding);
}
function startMatching(finding: string, compare: boolean) {
  scopeRead++;
  matching.value = { finding, compare, attempt: ++attempts };
}
function match(finding: string, target: AssetRef, name: string, basis?: bigint) {
  endMatching();
  matches.value.set(finding, { target, name, basis });
  adopting.value.delete(finding);
  preview.value = undefined;
}
function leave(finding: string) {
  endMatching();
  matches.value.delete(finding);
  adopting.value.delete(finding);
  select(finding, false);
}
function adopt(finding: string) {
  endMatching();
  matches.value.delete(finding);
  adopting.value.add(finding);
  if (!selected.value.includes(finding)) select(finding, true);
}
async function matchScope(finding: string) {
  const target = scope.value;
  if (!target) return;
  endMatching();
  const current = scopeRead;
  error.value = '';
  try {
    const response = await call(
      { oneofKind: 'read', read: model.Read.create({ target }) },
      working,
    );
    if (current !== scopeRead) return;
    const item = response.oneofKind === 'detail' ? response.detail.item : undefined;
    if (!item?.target || !HOST_KINDS.includes(item.kind)) throw Error(t('hostImport.errors.scope'));
    match(finding, item.target, display(item.fields.find((field) => field.name === 'name')));
  } catch (failure) {
    if (current === scopeRead) error.value = requestMessage(failure);
  }
}

/** The inventory revision that the chosen matches were reviewed against. */
async function reviewedRevision(): Promise<bigint> {
  const bases = new Set(
    selected.value.flatMap((finding) => matches.value.get(finding)?.basis ?? []),
  );
  if (bases.size > 1) throw Error(t('hostImport.errors.revisions'));
  const [basis] = bases;
  if (basis !== undefined) return basis;
  const response = await call(
    { oneofKind: 'prepare', prepare: model.Prepare.create() },
    model.WorkingContext.create(present({ ...working, expected: undefined })),
  );
  if (response.oneofKind !== 'actions') throw Error(t('hostImport.errors.importScope'));
  return response.actions.revision;
}
function selection(finding: string): model.HostSelection {
  const target = matches.value.get(finding)?.target;
  const observed = report.value?.findings.find((value) => value.key === finding);
  const kind =
    !target && observed && unclassified(observed) ? hostKind.value || undefined : undefined;
  return model.HostSelection.create(present({ key: finding, target, kind }));
}
async function prepare() {
  if (!preparable.value || preview.value) return;
  busy.value = true;
  error.value = '';
  try {
    revision.value = await reviewedRevision();
    const request = model.HostImport.create(
      present({
        report: report.value,
        source: refreshing.value ? '' : source.value,
        refresh: refreshing.value
          ? present({ host: props.host?.target, sourceRef: sourceRef.value })
          : undefined,
        selection: selected.value.map(selection),
        networkParts: networkParts.value,
      }),
    );
    const response = await call(
      { oneofKind: 'hostImport', hostImport: request },
      model.WorkingContext.create({ ...working, expected: revision.value }),
    );
    if (response.oneofKind === 'mutation') {
      emit('saved');
      return;
    }
    if (response.oneofKind !== 'preview') throw Error(t('hostImport.errors.preview'));
    preview.value = response.preview;
    inventory.read(response.preview.revision);
    for (const value of matches.value.values())
      if (value.basis === revision.value) value.basis = response.preview.revision;
  } catch (failure) {
    const reason = requestMessage(failure);
    const changed = failure instanceof Error && 'code' in failure && failure.code === 'ABORTED';
    error.value = changed ? t('hostImport.errors.changed', { reason }) : reason;
  } finally {
    busy.value = false;
  }
}
async function accept() {
  const reviewed = preview.value;
  if (busy.value || !reviewed?.id) return;
  const retrying = pending.value;
  busy.value = true;
  pending.value = true;
  error.value = '';
  try {
    const response = await call(
      { oneofKind: 'hostImport', hostImport: model.HostImport.create({ preview: reviewed.id }) },
      model.WorkingContext.create({ ...working, expected: reviewed.revision }),
    );
    if (response.oneofKind !== 'mutation') throw Error(t('hostImport.errors.commit'));
    emit('saved');
  } catch (failure) {
    const reason = requestMessage(failure);
    // A refused repetition does not say what happened to the first acceptance.
    if (!retrying && provenNotCommitted(failure)) {
      pending.value = false;
      preview.value = undefined;
      error.value = t('hostImport.errors.refused', { reason });
    } else error.value = t('hostImport.errors.unknown', { reason });
  } finally {
    busy.value = false;
  }
}
function back() {
  if (locked.value) return;
  if (preview.value) preview.value = undefined;
  else emit('close');
}

const inspectLink = (target: AssetRef) =>
  `#/?asset=${encodeURIComponent(target.assetId)}&incarnation=${encodeURIComponent(target.incarnation)}`;
const changeLabel = (name: string) => fieldLabels.get(name) ?? factName(name);
type PreviewRow = model.Preview['rows'][number];
function rowTitle(row: PreviewRow): string {
  const name = row.change?.changes.length
    ? display(row.change.changes.find((field) => field.name === 'name'))
    : '';
  return name ? t('hostImport.review.row', { diagnostic: row.diagnostic, name }) : row.diagnostic;
}
function previousClaim(row: PreviewRow, name: string): string {
  const previous = row.previousFields.find((field) => field.name === name);
  return previous
    ? t('hostImport.review.previous', { value: display(previous) })
    : t('hostImport.review.noPrevious');
}
const hostTitle = computed(() =>
  props.host
    ? {
        name: input(props.host.fields.find((field) => field.name === 'name')),
        id: props.host.target?.assetId.slice(-8) ?? '',
      }
    : undefined,
);
</script>

<template>
  <Dialog
    :title="$t(refreshing ? 'hostImport.title.refresh' : 'hostImport.title.import')"
    :dismissible="!locked"
    @close="back"
  >
    <q-form @submit="prepare">
      <q-card-section class="q-gutter-y-md">
        <p v-if="refreshing && hostTitle" class="text-break">
          {{ $t('hostImport.hint.refresh', hostTitle) }}
        </p>
        <p v-else>{{ $t('hostImport.hint.import') }}</p>

        <div v-show="!preview" class="q-gutter-y-md">
          <q-file
            v-model="file"
            v-bind="control"
            accept=".omloom,.bin"
            :max-file-size="MAX_REPORT_BYTES"
            :label="$t('hostImport.file')"
            @update:model-value="readFile"
            @rejected="error = $t('hostImport.errors.file.rejected')"
          >
            <template #prepend><q-icon name="o_upload_file" /></template>
          </q-file>
          <template v-if="refreshing && report">
            <q-select
              v-if="sources.length"
              v-model="sourceRef"
              v-bind="control"
              emit-value
              map-options
              :label="$t('hostImport.source.existing')"
              :options="sourceOptions"
              @update:model-value="chooseSource"
            />
            <template v-else>
              <p>{{ $t('hostImport.source.none') }}</p>
              <div>
                <q-btn
                  v-bind="secondary"
                  :disable="locked"
                  :label="$t('hostImport.source.manual')"
                  @click="matchManually"
                />
              </div>
            </template>
            <q-checkbox
              v-model="confirmed"
              :disable="locked"
              :label="$t('hostImport.source.confirm')"
            />
          </template>
          <template v-if="!refreshing">
            <q-input
              v-model="source"
              v-bind="control"
              maxlength="80"
              :label="$t('hostImport.source.name')"
              :rules="rules.required"
              lazy-rules
            />
            <p class="text-grey-8">{{ $t('hostImport.source.hint') }}</p>
          </template>

          <section v-if="report" class="q-gutter-y-md">
            <h3>{{ $t('hostImport.collection.title', { platform: report.platform }) }}</h3>
            <p>{{ $t('hostImport.collection.observed', { time: observedAt }) }}</p>
            <q-list v-if="report.coverage.length" bordered separator class="rounded-borders">
              <q-item v-for="coverage in report.coverage" :key="coverage.module">
                <q-item-section class="text-break">
                  <q-item-label class="text-weight-medium">{{
                    $t('hostImport.collection.coverage', {
                      module: coverage.module,
                      status: coverage.status,
                    })
                  }}</q-item-label>
                  <q-item-label v-if="coverage.detail" caption>{{ coverage.detail }}</q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
            <p>{{ $t('hostImport.collection.identity') }}</p>
            <q-banner v-if="anonymous" rounded role="note" class="bg-warning text-dark">{{
              $t('hostImport.collection.anonymous')
            }}</q-banner>
            <q-expansion-item
              v-if="unattributed.length"
              header-class="q-px-none"
              :label="$t('hostImport.collection.unattributed')"
            >
              <q-list dense>
                <q-item v-for="(bind, index) in unattributed" :key="index" class="q-px-none">
                  <q-item-section class="text-break">{{
                    $t('hostImport.collection.unowned', {
                      protocol: bind.value?.protocol,
                      family: bind.value?.family,
                      address: bind.value?.bind,
                      port: bind.value?.port,
                    })
                  }}</q-item-section>
                </q-item>
              </q-list>
            </q-expansion-item>

            <HostFindingCard
              v-for="finding in report.findings"
              :key="finding.key"
              v-model:kind="hostKind"
              :finding="finding"
              :report="report"
              :selected="selected.includes(finding.key)"
              :match="matches.get(finding.key)?.name"
              :adopting="adopting.has(finding.key)"
              :refreshing="refreshing"
              :mapped="mapped.has(finding.key)"
              :identifiable="!refreshing || anonymous"
              :scoped="!!scope && (unclassified(finding) || (manual && finding.key === 'hardware'))"
              :adoptable="!refreshing && anonymous && !(host && finding.key === 'hardware')"
              :disable="locked"
              @update:selected="select(finding.key, $event)"
              @find="startMatching(finding.key, false)"
              @compare="startMatching(finding.key, true)"
              @scope="matchScope(finding.key)"
              @clear="matches.delete(finding.key)"
              @leave="leave(finding.key)"
              @adopt="adopt(finding.key)"
            >
              <HostFindingMatch
                v-if="matching?.finding === finding.key"
                :key="matching.attempt"
                :finding="finding"
                :working="working"
                :kind="hostKind"
                :compare="matching.compare"
                :custody="custody"
                :disable="locked"
                @match="(target, name, basis) => match(finding.key, target, name, basis)"
              />
            </HostFindingCard>

            <q-card
              v-if="report.network"
              flat
              bordered
              role="group"
              :aria-label="$t('hostImport.network.title')"
            >
              <q-card-section class="q-gutter-y-sm">
                <h3>{{ $t('hostImport.network.title') }}</h3>
                <p>{{ $t('hostImport.network.hint') }}</p>
                <div class="column">
                  <q-checkbox
                    v-for="part in networkOptions"
                    :key="part.value"
                    v-model="networkParts"
                    :val="part.value"
                    :disable="locked"
                    :label="part.label"
                  />
                </div>
                <q-expansion-item header-class="q-px-none" :label="$t('hostImport.network.review')">
                  <div class="q-gutter-y-sm text-break">
                    <p>{{ report.network.socketCoverage }}</p>
                    <p>{{ report.network.routeCoverage }}</p>
                    <p>{{ report.network.applicationCoverage }}</p>
                    <p>{{ report.network.packetFilterCoverage }}</p>
                    <q-list dense>
                      <q-item
                        v-for="(route, index) in report.network.routes"
                        :key="`route-${index}`"
                        class="q-px-none"
                      >
                        <q-item-section>{{
                          $t('hostImport.network.route', {
                            family: route.family,
                            destination: route.destination,
                            gateway: route.gateway,
                            interface: route.interface,
                            flags: route.flags,
                          })
                        }}</q-item-section>
                      </q-item>
                      <q-item
                        v-for="rule in report.network.rules"
                        :key="rule.subject"
                        class="q-px-none"
                      >
                        <q-item-section>{{
                          $t('hostImport.network.rule', {
                            subject: rule.subject,
                            action: rule.action,
                          })
                        }}</q-item-section>
                      </q-item>
                    </q-list>
                  </div>
                </q-expansion-item>
              </q-card-section>
            </q-card>
          </section>
        </div>

        <section v-if="preview" class="q-gutter-y-md">
          <h3>{{ $t('hostImport.review.title', { count: preview.rows.length }) }}</h3>
          <p v-if="refreshing" class="text-break">
            {{ $t('hostImport.review.source', { source: chosenSource?.label }) }}
          </p>
          <q-list bordered separator class="rounded-borders">
            <q-item v-for="row in preview.rows" :key="row.row">
              <q-item-section class="text-break">
                <q-item-label class="text-weight-medium">{{ rowTitle(row) }}</q-item-label>
                <q-item-label v-if="row.change?.target"
                  ><a :href="inspectLink(row.change.target)" target="_blank" rel="noopener">{{
                    $t('hostImport.review.inspect')
                  }}</a></q-item-label
                >
                <template v-if="refreshing || anonymous">
                  <template v-for="field in row.change?.changes" :key="field.name">
                    <q-item-label caption>{{ changeLabel(field.name) }}</q-item-label>
                    <q-item-label
                      >{{ previousClaim(row, field.name) }}
                      {{
                        $t('hostImport.review.observed', { value: display(field) })
                      }}</q-item-label
                    >
                  </template>
                </template>
                <AddressDelta v-if="row.addresses" :value="row.addresses" class="q-mt-md" />
              </q-item-section>
            </q-item>
          </q-list>
        </section>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-bind="inline"
          :disable="locked"
          :label="$t(preview ? 'hostImport.back' : 'hostImport.cancel')"
          @click="back"
        />
        <q-btn
          v-if="!preview"
          v-bind="primary"
          type="submit"
          :disable="!preparable"
          :label="$t('hostImport.prepare')"
        />
        <q-btn
          v-else-if="preview.id"
          v-bind="primary"
          :disable="busy"
          :label="$t(pending ? 'hostImport.retry' : 'hostImport.accept')"
          @click="accept"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
