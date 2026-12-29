<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import IdentityCandidateReview from './IdentityCandidateReview.vue';
import { call, display, key, model, requestMessage, type AssetKind, type AssetRef } from './api';
import { HOST_KINDS, unclassified } from './host-finding';
import { present } from '@/services/present';

const props = defineProps<{
  finding: model.HostFinding;
  working: model.WorkingContext;
  /** The host type chosen for an execution host of unknown type. */
  kind: AssetKind;
  /** Start from recorded identity evidence instead of a name search. */
  compare: boolean;
  /** Only resources that this source already describes may be offered. */
  custody?: { host: AssetRef; sourceRef: string } | undefined;
  disable: boolean;
}>();
const emit = defineEmits<{ match: [target: AssetRef, name: string, revision: bigint] }>();
const { t } = useI18n();

const MAX_COMPARED = 2;
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };

type Results = {
  items: model.Item[];
  explanations: model.IdentityCandidateExplanation[];
  next: string | undefined;
  revision: bigint;
};
const search = ref('');
const byEvidence = ref(props.compare);
const results = ref<Results>();
const compared = ref<model.Item[]>([]);
const error = ref('');

const isCompared = (item: model.Item) =>
  compared.value.some((value) => key(value.target) === key(item.target));
const nameOf = (item: model.Item) => display(item.fields.find((field) => field.name === 'name'));
const reasons = (index: number) => {
  const explanation = results.value?.explanations[index];
  if (!explanation) return [];
  return (['matches', 'conflicts', 'unknowns'] as const).flatMap((group) =>
    explanation[group].map((reason) => ({
      id: `${group}/${reason}`,
      text: t(`hostImport.matching.${group}`, { reason }),
    })),
  );
};
const empty = computed(() => byEvidence.value && results.value?.items.length === 0);

let generation = 0;
onBeforeUnmount(() => {
  generation++;
});

async function searched(cursor: string | undefined): Promise<Results> {
  const response = await call({
    oneofKind: 'query',
    query: model.Query.create(
      present({
        kinds: unclassified(props.finding) ? HOST_KINDS : [props.finding.kind],
        search: search.value,
        roots: props.working.roots,
        focus: props.working.focus,
        columns: ['name'],
        limit: 25,
        cursor,
      }),
    ),
  });
  if (response.oneofKind !== 'page') throw Error(t('hostImport.errors.matches'));
  return {
    items: response.page.items,
    explanations: [],
    next: response.page.next,
    revision: response.page.revision,
  };
}
async function explained(cursor: string | undefined): Promise<Results> {
  const response = await call(
    {
      oneofKind: 'findIdentityCandidates',
      findIdentityCandidates: model.FindIdentityCandidates.create(
        present({
          finding: props.finding,
          kind: unclassified(props.finding) ? props.kind || undefined : undefined,
          cursor,
        }),
      ),
    },
    props.working,
  );
  if (response.oneofKind !== 'identityCandidates') throw Error(t('hostImport.errors.candidates'));
  const { items, explanations, next, revision } = response.identityCandidates;
  return { items, explanations, next, revision };
}
async function permitted(found: Results): Promise<Results> {
  if (!props.custody || !found.items.length) return found;
  const { host, sourceRef } = props.custody;
  const targets = found.items.flatMap((item) => (item.target ? [item.target] : []));
  const response = await call(
    {
      oneofKind: 'hostSources',
      hostSources: model.HostSources.create({ host, probe: { sourceRef, targets } }),
    },
    props.working,
  );
  if (response.oneofKind !== 'hostSourceOptions') throw Error(t('hostImport.errors.custody'));
  const matchable = new Set(
    response.hostSourceOptions.sources.flatMap((source) => source.matchableTargets.map(key)),
  );
  const kept = found.items.flatMap((item, index) =>
    matchable.has(key(item.target)) ? [index] : [],
  );
  return {
    ...found,
    items: kept.map((index) => found.items[index]!),
    explanations: kept.flatMap((index) => found.explanations[index] ?? []),
  };
}
async function read(cursor?: string) {
  const current = ++generation;
  error.value = '';
  compared.value = [];
  try {
    const found = await permitted(await (byEvidence.value ? explained(cursor) : searched(cursor)));
    if (current === generation) results.value = found;
  } catch (failure) {
    if (current === generation) error.value = requestMessage(failure);
  }
}
function find() {
  byEvidence.value = false;
  void read();
}
function toggleCompared(item: model.Item) {
  compared.value = isCompared(item)
    ? compared.value.filter((value) => key(value.target) !== key(item.target))
    : [...compared.value, item];
}
function confirm(item: model.Item) {
  if (item.target && results.value)
    emit('match', item.target, nameOf(item), results.value.revision);
}
onMounted(read);
</script>

<template>
  <section class="q-gutter-y-sm" :aria-label="$t('hostImport.matching.title')">
    <p>{{ $t('hostImport.matching.hint') }}</p>
    <q-input
      v-model="search"
      outlined
      dense
      :disable="disable"
      :label="$t('hostImport.matching.search')"
      @update:model-value="find"
      @keydown.enter.prevent
    />
    <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
      error
    }}</q-banner>
    <q-skeleton v-else-if="!results" type="text" width="60%" />
    <p v-else-if="empty" role="status">{{ $t('hostImport.matching.none') }}</p>
    <template v-if="results?.items.length">
      <q-list
        tag="ul"
        bordered
        separator
        class="rounded-borders q-pa-none"
        :aria-label="$t('hostImport.matching.results')"
      >
        <q-item v-for="(item, index) in results.items" :key="key(item.target)" tag="li">
          <q-item-section class="text-break">
            <q-item-label>{{ nameOf(item) }} · {{ item.target?.assetId.slice(-8) }}</q-item-label>
            <q-item-label v-for="reason in reasons(index)" :key="reason.id" caption>{{
              reason.text
            }}</q-item-label>
            <div class="row justify-end">
              <q-btn
                v-bind="inline"
                :disable="disable || (compared.length === MAX_COMPARED && !isCompared(item))"
                :label="
                  $t(
                    isCompared(item) ? 'hostImport.matching.remove' : 'hostImport.matching.compare',
                  )
                "
                @click="toggleCompared(item)"
              />
            </div>
          </q-item-section>
        </q-item>
      </q-list>
      <p v-if="results.items.length > 1" class="text-grey-8">
        {{ $t('hostImport.matching.ambiguous') }}
      </p>
      <IdentityCandidateReview
        v-if="compared.length"
        :finding="finding"
        :candidates="compared"
        @confirm="confirm"
      />
    </template>
    <q-btn
      v-if="results?.next"
      v-bind="inline"
      :disable="disable"
      :label="$t('hostImport.matching.next')"
      @click="read(results.next)"
    />
  </section>
</template>
