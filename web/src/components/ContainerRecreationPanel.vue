<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, display, identityName, key, model, requestMessage, type AssetRef } from './api';
import { factName } from './equipment-fields';
import { present } from '@/services/present';

const props = defineProps<{
  working: model.WorkingContext;
  writable: boolean;
  visibleWorkloads: AssetRef[];
  refreshCurrent: () => Promise<void>;
}>();
const emit = defineEmits<{
  changed: [];
  open: [target: AssetRef];
  indicators: [targets: AssetRef[], incomplete: boolean];
}>();
const { t } = useI18n();

const INTERRUPTED = ['INTERNAL', 'UNAVAILABLE', 'DEADLINE_EXCEEDED', 'DATA_LOSS'];
const primary = { unelevated: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };

const page = ref<model.ContainerRecreationPage>();
const pageCursor = ref<string>();
const shown = ref(false);
const busy = ref(false);
const error = ref('');
const selected = ref<model.ContainerRecreationCandidate>();
/** Keys of the chosen resources; empty while nothing is chosen. */
const workload = ref('');
const former = ref('');
const useExisting = ref(false);
const reviewTarget = ref<AssetRef>();
const indicatorsLoading = ref(false);

const reviewWorking = computed(() =>
  reviewTarget.value ? model.WorkingContext.create({ roots: [reviewTarget.value] }) : props.working,
);
const association = computed(() =>
  selected.value?.associations.find(
    (value) => workload.value && key(value.workload?.target) === workload.value,
  ),
);
const formerInstance = computed(() =>
  association.value?.formerInstances.find(
    (item) => former.value && key(item.target) === former.value,
  ),
);
const confirmable = computed(
  () => !busy.value && !!association.value && (!selected.value?.existing || useExisting.value),
);
const candidateName = (candidate: model.ContainerRecreationCandidate) =>
  display(candidate.fields.find((field) => field.name === 'name'));
const time = (milliseconds: bigint) => new Date(Number(milliseconds)).toLocaleString();

let generation = 0;
let indicatorGeneration = 0;
onBeforeUnmount(() => {
  generation++;
  indicatorGeneration++;
});

function clearSelection() {
  selected.value = undefined;
  workload.value = '';
  former.value = '';
  useExisting.value = false;
}
function clearPage() {
  clearSelection();
  page.value = undefined;
  pageCursor.value = undefined;
}
function select(candidate: model.ContainerRecreationCandidate) {
  clearSelection();
  selected.value = candidate;
  if (candidate.associations.length === 1)
    workload.value = key(candidate.associations[0]?.workload?.target);
}

async function load(cursor?: string, selectSingle = false, availability = false) {
  const current = ++generation;
  busy.value = true;
  error.value = '';
  try {
    const query = model.ContainerRecreationQuery.create(
      present({ cursor, pageSize: availability ? 1 : undefined }),
    );
    const result = await call(
      { oneofKind: 'containerRecreations', containerRecreations: query },
      model.WorkingContext.create(present({ ...reviewWorking.value, expected: undefined })),
    );
    if (current !== generation) return;
    if (result.oneofKind !== 'containerRecreationPage')
      throw Error(t('containerRecreation.errors.review'));
    clearSelection();
    page.value = result.containerRecreationPage;
    pageCursor.value = cursor;
    const [only, ...others] = page.value.candidates;
    if (selectSingle && only && !others.length && !page.value.next) select(only);
  } catch (failure) {
    if (current !== generation) return;
    clearPage();
    error.value = requestMessage(failure);
  } finally {
    if (current === generation) {
      busy.value = false;
      if (
        availability &&
        !shown.value &&
        page.value &&
        props.working.expected !== undefined &&
        page.value.revision < props.working.expected
      )
        void loadAvailability();
    }
  }
}
function loadAvailability() {
  return load(undefined, false, true);
}

async function loadIndicators() {
  const current = ++indicatorGeneration;
  const roots = props.visibleWorkloads;
  if (!roots.length) {
    emit('indicators', [], false);
    indicatorsLoading.value = false;
    return;
  }
  indicatorsLoading.value = true;
  try {
    const result = await call(
      {
        oneofKind: 'containerRecreations',
        containerRecreations: model.ContainerRecreationQuery.create({ indicatorsOnly: true }),
      },
      model.WorkingContext.create({ roots }),
    );
    if (current !== indicatorGeneration) return;
    if (result.oneofKind !== 'containerRecreationPage')
      throw Error(t('containerRecreation.errors.indicators'));
    emit(
      'indicators',
      result.containerRecreationPage.indicatedWorkloads,
      !!result.containerRecreationPage.next,
    );
  } catch {
    // The table then offers a check for every workload instead of the indicators.
    if (current === indicatorGeneration) emit('indicators', [], true);
  } finally {
    if (current === indicatorGeneration) indicatorsLoading.value = false;
  }
}

/** The connection broke before the server stated whether the action was recorded. */
function interruptedRecording(failure: unknown): boolean {
  if (!(failure instanceof Error) || !('code' in failure)) return false;
  const meta = 'meta' in failure ? failure.meta : undefined;
  if (meta && typeof meta === 'object' && 'omloom-mutation-outcome' in meta) return false;
  return INTERRUPTED.some((code) => code === failure.code);
}
async function decide(dismiss: boolean, next = false) {
  const candidate = selected.value;
  const revision = page.value?.revision;
  const chosen = association.value?.workload?.target;
  if (!candidate || revision === undefined || busy.value || (!dismiss && !chosen)) return;
  const current = generation;
  busy.value = true;
  error.value = '';
  const working = model.WorkingContext.create({ ...reviewWorking.value, expected: revision });
  const retired = formerInstance.value?.target;
  const command: model.Request['command'] = dismiss
    ? {
        oneofKind: 'dismissContainerRecreation',
        dismissContainerRecreation: model.DismissContainerRecreation.create({
          candidate: candidate.id,
        }),
      }
    : {
        oneofKind: 'recordContainer',
        recordContainer: model.ContainerRecording.create(
          present({
            discoveryCandidate: candidate.id,
            source: retired ?? chosen,
            workload: chosen,
            retireOld: !!retired,
            existing: useExisting.value ? candidate.existing?.target : undefined,
          }),
        ),
      };
  try {
    let result: Awaited<ReturnType<typeof call>>;
    try {
      result = await call(command, working);
    } catch (failure) {
      if (dismiss || current !== generation || !interruptedRecording(failure)) throw failure;
      // The server owns exact replay. Retry the same physical RPC only while
      // this submission is active; a new revision would be a different action.
      result = await call(command, working);
    }
    if (result.oneofKind !== 'mutation') throw Error(t('containerRecreation.errors.result'));
    if (current !== generation) {
      // The inventory remains owned by the parent even after this panel unmounts.
      void props.refreshCurrent();
      return;
    }
    const target = result.mutation.targets[0];
    clearSelection();
    if (!dismiss && !next && target) {
      shown.value = false;
      emit('open', target);
    }
    emit('changed');
    await load();
    if (current + 1 === generation && next && page.value?.candidates[0])
      select(page.value.candidates[0]);
  } catch (failure) {
    if (interruptedRecording(failure)) void props.refreshCurrent();
    if (current !== generation) return;
    clearSelection();
    await load();
    if (current + 1 === generation) error.value = requestMessage(failure);
  } finally {
    if (current === generation) busy.value = false;
  }
}

watch(
  [() => props.working.roots.map(key).join('|'), () => key(props.working.focus)],
  () => {
    shown.value = false;
    reviewTarget.value = undefined;
    clearPage();
    void loadAvailability();
  },
  { immediate: true },
);
watch(
  [() => props.visibleWorkloads, () => props.working.expected],
  ([targets], previous) => {
    if (targets.map(key).join('|') !== previous?.[0]?.map(key).join('|'))
      emit('indicators', [], false);
    if (previous?.length && !shown.value) void loadAvailability();
    void loadIndicators();
  },
  { immediate: true },
);

function showFor(target: AssetRef) {
  const selectSingle = !busy.value && !indicatorsLoading.value;
  reviewTarget.value = target;
  shown.value = true;
  clearPage();
  void load(undefined, selectSingle);
}
function closeReview() {
  shown.value = false;
  reviewTarget.value = undefined;
  clearPage();
  void loadAvailability();
}
function openReview() {
  shown.value = true;
  void load();
}
defineExpose({ showFor });
</script>

<template>
  <q-btn
    v-if="error && !shown"
    v-bind="secondary"
    :disable="busy"
    :label="$t('containerRecreation.retryAvailability')"
    @click="openReview"
  />
  <q-btn
    v-else-if="page?.candidates.length || page?.next || pageCursor"
    v-bind="secondary"
    :label="$t('containerRecreation.open')"
    @click="openReview"
  />
  <Dialog
    v-if="shown"
    :title="$t('containerRecreation.title')"
    :dismissible="!busy"
    @close="closeReview"
  >
    <q-card-section class="q-gutter-y-md">
      <template v-if="error">
        <q-banner role="alert" rounded class="bg-negative text-white">{{ error }}</q-banner>
        <div v-if="!busy">
          <q-btn v-bind="secondary" :label="$t('containerRecreation.retry')" @click="load()" />
        </div>
      </template>

      <template v-if="!selected">
        <div
          v-if="busy && !page"
          role="status"
          class="q-gutter-y-sm"
          :aria-label="$t('containerRecreation.loading')"
        >
          <q-skeleton v-for="row in 3" :key="row" type="QToolbar" />
        </div>
        <q-list v-else-if="page?.candidates.length" bordered separator class="rounded-borders">
          <q-item v-for="candidate in page.candidates" :key="candidate.id">
            <q-item-section>
              <q-btn
                v-bind="inline"
                align="left"
                class="q-px-sm"
                :disable="busy"
                :label="$t('containerRecreation.possible', { name: candidateName(candidate) })"
                @click="select(candidate)"
              />
              <q-item-label caption class="q-px-sm text-break"
                >{{ identityName(candidate.runtime) }} · {{ candidate.source }} ·
                {{ time(candidate.observedAt) }}</q-item-label
              >
            </q-item-section>
          </q-item>
        </q-list>
        <p v-else-if="page">{{ $t('containerRecreation.none') }}</p>
        <div v-if="page?.next || pageCursor" class="row q-gutter-sm">
          <q-btn
            v-if="page?.next"
            v-bind="secondary"
            :disable="busy"
            :label="$t('containerRecreation.more')"
            @click="load(page.next)"
          />
          <q-btn
            v-if="pageCursor"
            v-bind="inline"
            :disable="busy"
            :label="$t('containerRecreation.first')"
            @click="load()"
          />
        </div>
      </template>

      <template v-else>
        <h3>{{ $t('containerRecreation.reported.title') }}</h3>
        <q-list bordered separator class="rounded-borders">
          <q-item v-for="field in selected.fields" :key="field.name">
            <q-item-section>
              <q-item-label caption>{{ factName(field.name) }}</q-item-label>
              <q-item-label class="text-break">{{ display(field) }}</q-item-label>
            </q-item-section>
          </q-item>
          <q-item
            v-for="[name, value] in [
              ['runtime', identityName(selected.runtime)],
              ['source', selected.source],
              ['observed', time(selected.observedAt)],
            ]"
            :key="name"
          >
            <q-item-section>
              <q-item-label caption>{{ $t(`containerRecreation.reported.${name}`) }}</q-item-label>
              <q-item-label class="text-break">{{ value }}</q-item-label>
            </q-item-section>
          </q-item>
        </q-list>

        <p v-if="!selected.associations.length" class="text-grey-8">
          {{ $t('containerRecreation.tooMany') }}
        </p>
        <section v-else role="radiogroup" :aria-label="$t('containerRecreation.association')">
          <h3>{{ $t('containerRecreation.association') }}</h3>
          <div v-for="option in selected.associations" :key="key(option.workload?.target)">
            <q-radio
              v-model="workload"
              :val="key(option.workload?.target)"
              :disable="busy"
              :label="identityName(option.workload)"
              @update:model-value="former = ''"
            />
            <q-list dense class="q-pl-lg">
              <q-item v-for="reason in option.reasons" :key="reason" class="text-grey-8"
                ><q-item-section>{{ reason }}</q-item-section></q-item
              >
            </q-list>
          </div>
        </section>
        <section
          v-if="association"
          role="radiogroup"
          :aria-label="$t('containerRecreation.former.title')"
        >
          <h3>{{ $t('containerRecreation.former.title') }}</h3>
          <div>
            <q-radio
              v-model="former"
              val=""
              :disable="busy"
              :label="$t('containerRecreation.former.keep')"
            />
          </div>
          <div v-for="item in association.formerInstances" :key="key(item.target)">
            <q-radio
              v-model="former"
              :val="key(item.target)"
              :disable="busy"
              :label="$t('containerRecreation.former.retire', { name: identityName(item) })"
            />
            <q-list dense class="q-pl-lg">
              <q-item
                v-for="field in item.fields.filter((value) => value.name !== 'name')"
                :key="field.name"
              >
                <q-item-section>
                  <q-item-label caption>{{ factName(field.name) }}</q-item-label>
                  <q-item-label class="text-break">{{ display(field) }}</q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
          </div>
        </section>
        <q-checkbox
          v-if="selected.existing"
          v-model="useExisting"
          :disable="busy"
          :label="$t('containerRecreation.useExisting', { name: identityName(selected.existing) })"
        />
        <p class="text-grey-8">{{ $t('containerRecreation.hint') }}</p>
      </template>
    </q-card-section>
    <q-card-actions v-if="selected" align="right">
      <q-btn
        v-bind="inline"
        :disable="busy"
        :label="$t('containerRecreation.later')"
        @click="clearSelection"
      />
      <q-btn
        v-if="selected.dismissAllowed"
        v-bind="inline"
        :disable="busy"
        :label="$t('containerRecreation.dismiss')"
        @click="decide(true)"
      />
      <template v-if="writable">
        <q-btn
          v-bind="secondary"
          :disable="!confirmable"
          :label="$t('containerRecreation.confirmNext')"
          @click="decide(false, true)"
        />
        <q-btn
          v-bind="primary"
          :disable="!confirmable"
          :label="$t('containerRecreation.confirm')"
          @click="decide(false)"
        />
      </template>
    </q-card-actions>
  </Dialog>
</template>
