<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import type { QExpansionItem } from 'quasar';
import {
  call,
  model,
  AssetKind as K,
  key,
  input,
  requestMessage,
  isAccessFailure,
  type AssetRef,
} from './api';
import PlacementSearch from './PlacementSearch.vue';
import { useCurrentRead } from '@/composables/use-current-read';
import { present } from '@/services/present';

const props = defineProps<{
  target: AssetRef;
  working: model.WorkingContext;
  anchor?: model.Item;
  plan?: boolean;
  restore?: model.EvaluateRequirements | undefined;
}>();
const emit = defineEmits<{
  configure: [query: model.EvaluateRequirements];
  remember: [query?: model.EvaluateRequirements];
  inspect: [target: AssetRef, correct: boolean];
}>();
const { t } = useI18n();

const R = model.RequirementReason;
const S = model.RequirementState;
const eligible = [K.POWER_FEED, K.PORT, K.DEVICE, K.PHYSICAL_COMPONENT];
const LETTERS = ['A', 'B'] as const;
const MAX_BOUNDARIES = 8;
const REASONS: Partial<Record<model.RequirementReason, string>> = {
  [R.MISSING]: 'missing',
  [R.SCOPE_MISMATCH]: 'scopeMismatch',
  [R.CYCLE]: 'cycle',
  [R.RESTRICTED]: 'restricted',
  [R.UNSUPPORTED]: 'unsupported',
  [R.INCOMPLETE]: 'incomplete',
  [R.MISMATCH]: 'mismatch',
  [R.MATCH]: 'match',
};
const button = { rounded: true, noCaps: true, color: 'primary' };

type Resource = model.PowerPathResource;
const restored = props.restore?.nodes[0]?.expression;
const restoredPaths = restored?.oneofKind === 'powerPaths' ? restored.powerPaths : undefined;
const sources = ref<(Resource | undefined)[]>(
  restoredPaths?.sources.map((target) => ({ target })) ?? [undefined, undefined],
);
const boundaries = ref<Resource[]>(restoredPaths?.boundaries.map((target) => ({ target })) ?? []);
const choices = ref<Resource[]>([]);
const choicesRevision = ref<bigint>();
const candidate = ref<Resource>();
const busy = ref(false);
const choosing = ref(false);
const error = ref('');
const choicesError = ref('');
const result = ref<model.RequirementEvaluation>();
const opened = ref(!!restoredPaths);
const boundariesOpened = ref(false);
const heading = ref<HTMLElement>();
const boundaryPanel = ref<QExpansionItem>();
const evidence = computed(() => result.value?.results[0]);
const shared = computed(() =>
  evidence.value?.state === S.FAILED ? evidence.value.target : undefined,
);
const duplicateInput = computed(
  () =>
    !!sources.value[0]?.target && key(sources.value[0]?.target) === key(sources.value[1]?.target),
);
let active: AbortController | undefined;
let choicesRequest: AbortController | undefined;
let initialized = false;

function name(resource?: Resource) {
  return (
    resource?.name ||
    (resource?.target
      ? t('powerPaths.resource', { id: resource.target.assetId.slice(-8) })
      : t('powerPaths.unknownInput'))
  );
}
function fromItem(item?: model.Item): Resource | undefined {
  return item?.target
    ? present({
        target: item.target,
        name: input(item.fields.find((field) => field.name === 'name')) || undefined,
      })
    : undefined;
}
function isShared(resource: Resource) {
  return !!shared.value && key(resource.target) === key(shared.value);
}
function changed() {
  active?.abort();
  active = undefined;
  busy.value = false;
  result.value = undefined;
  error.value = '';
  emit('remember');
}
function source(index: number, item?: Resource) {
  sources.value[index] = item;
  changed();
}
function addBoundary() {
  const added = candidate.value;
  if (!added?.target || boundaries.value.some((item) => key(item.target) === key(added.target)))
    return;
  boundaries.value.push(added);
  changed();
}
function removeBoundary(index: number) {
  boundaries.value.splice(index, 1);
  changed();
}
function currentQuery() {
  return model.EvaluateRequirements.create({
    anchor: props.target,
    root: 0,
    nodes: [
      {
        expression: {
          oneofKind: 'powerPaths',
          powerPaths: {
            sources: sources.value.map((item) => item!.target!),
            boundaries: boundaries.value.map((item) => item.target!),
          },
        },
      },
    ],
  });
}
/** Shows the current names of the chosen resources. */
function restoreLabels(resources: Resource[]) {
  for (const resource of resources) {
    for (const selected of [...sources.value, ...boundaries.value]) {
      if (!selected || key(selected.target) !== key(resource.target)) continue;
      if (resource.name === undefined) delete selected.name;
      else selected.name = resource.name;
    }
  }
}
function forgetLabels() {
  for (const selected of [...sources.value, ...boundaries.value])
    if (selected) delete selected.name;
  choices.value = [];
  choicesRevision.value = undefined;
  choicesRequest?.abort();
  choicesRequest = undefined;
  choosing.value = false;
  initialized = false;
}
/** A quiet check leaves the panel usable and returns false when the person has started something else. */
async function check({ restoreFocus = false, quiet = false } = {}) {
  active?.abort();
  error.value = '';
  if (!sources.value.every((item) => item?.target)) return true;
  const query = currentQuery();
  if (props.plan) {
    emit('configure', query);
    return true;
  }
  const request = new AbortController();
  active = request;
  busy.value = !quiet;
  emit('remember', query);
  try {
    const known = props.working.expected;
    const response = await call(
      { oneofKind: 'evaluateRequirements', evaluateRequirements: query },
      model.WorkingContext.create(present({ ...props.working, expected: undefined })),
      request.signal,
    );
    if (active !== request || request.signal.aborted) return false;
    if (response.oneofKind !== 'requirementEvaluation') throw Error(t('powerPaths.errors.result'));
    if (known !== undefined && response.requirementEvaluation.revision < known)
      throw Error(t('powerPaths.errors.changed'));
    result.value = response.requirementEvaluation;
    if (evidence.value?.reason === R.RESTRICTED) forgetLabels();
    restoreLabels(evidence.value?.powerPaths.flatMap((path) => path.nodes) ?? []);
    if (restoreFocus) {
      await nextTick();
      if (active === request) heading.value?.focus();
    }
  } catch (failure) {
    if (active !== request) return false;
    result.value = undefined;
    if (isAccessFailure(failure)) forgetLabels();
    error.value = requestMessage(failure);
  } finally {
    if (active === request) {
      active = undefined;
      busy.value = false;
    }
  }
  return true;
}
async function initialize(quiet = false) {
  if (initialized || choicesRequest || props.plan) return;
  choicesError.value = '';
  if (props.anchor?.kind === K.POWER_FEED) {
    initialized = true;
    if (!sources.value[0]) sources.value[0] = fromItem(props.anchor);
    return;
  }
  const request = new AbortController();
  choicesRequest = request;
  choosing.value = !quiet;
  // The answer names no revision, but it is at least as new as the page is now.
  const known = props.working.expected;
  try {
    const reply = await call(
      { oneofKind: 'read', read: model.Read.create({ target: props.target, powerInputs: true }) },
      model.WorkingContext.create(present({ ...props.working, expected: undefined })),
      request.signal,
    );
    if (choicesRequest !== request || request.signal.aborted) return;
    if (reply.oneofKind !== 'detail' || !reply.detail.powerInputs)
      throw Error(t('powerPaths.errors.choices'));
    choices.value = reply.detail.powerInputs.inputs;
    choicesRevision.value = known;
    initialized = true;
    restoreLabels(choices.value);
    // Later reads never fill in inputs that the person may have cleared.
    if (
      !quiet &&
      reply.detail.powerInputs.complete &&
      choices.value.length === 2 &&
      !sources.value.some(Boolean)
    )
      sources.value = choices.value.map((choice) => ({ ...choice }));
  } catch (failure) {
    if (choicesRequest === request) choicesError.value = requestMessage(failure);
  } finally {
    if (choicesRequest === request) {
      choicesRequest = undefined;
      choosing.value = false;
    }
  }
}
function reset() {
  active?.abort();
  choicesRequest?.abort();
  active = undefined;
  choicesRequest = undefined;
  sources.value = [undefined, undefined];
  boundaries.value = [];
  choices.value = [];
  choicesRevision.value = undefined;
  candidate.value = undefined;
  initialized = false;
  choosing.value = false;
  choicesError.value = '';
  changed();
  if (opened.value) void initialize();
}
watch(() => key(props.target) + props.working.roots.map(key).join('|'), reset);
watch(opened, (shown) => {
  if (shown) void initialize();
});
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => (opened.value ? choicesRevision.value : undefined),
  busy: () => choosing.value,
  read: () => {
    initialized = false;
    return initialize(true);
  },
});
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => (opened.value ? result.value?.revision : undefined),
  busy: () => busy.value,
  read: () => check({ quiet: true }),
});
watch(
  () => fromItem(props.anchor),
  (anchor) => {
    if (anchor) restoreLabels([anchor]);
  },
);
// A closed search forgets its text, so what it had found must not stay ready to add.
watch([opened, boundariesOpened], () => {
  candidate.value = undefined;
});
onBeforeUnmount(() => {
  active?.abort();
  choicesRequest?.abort();
  active = undefined;
  choicesRequest = undefined;
});
onMounted(() => {
  if (!restoredPaths) return;
  void initialize();
  void check({ restoreFocus: true });
});
const explanation = computed(() => {
  const reason = evidence.value?.reason;
  if (reason === R.MISMATCH && duplicateInput.value) return t('powerPaths.reasons.sameInput');
  return t(`powerPaths.reasons.${(reason !== undefined && REASONS[reason]) || 'other'}`);
});
const conclusion = computed(() => {
  if (result.value?.state === S.SATISFIED) return t('powerPaths.result.separate');
  if (!shared.value) return t('powerPaths.result.open');
  return t('powerPaths.result.shared', {
    name: name(evidence.value?.powerPaths.flatMap((path) => path.nodes).find(isShared)),
  });
});
function inspect(target: AssetRef | undefined, correct = false) {
  if (target) emit('inspect', target, correct);
}
function chooseBoundaries() {
  boundariesOpened.value = true;
  (boundaryPanel.value?.$el as HTMLElement | undefined)
    ?.querySelector<HTMLElement>('.q-item')
    ?.focus();
}
</script>

<template>
  <q-card
    flat
    bordered
    role="group"
    class="power-paths q-my-md"
    :aria-label="$t('powerPaths.region')"
  >
    <q-expansion-item
      v-model="opened"
      :label="$t(plan ? 'powerPaths.configure' : 'powerPaths.compare')"
    >
      <div v-if="opened" class="q-pa-md q-gutter-y-md">
        <p>{{ $t('powerPaths.hint') }}</p>
        <section
          v-for="(letter, i) in LETTERS"
          :key="letter"
          class="q-gutter-y-sm"
          :aria-label="$t('powerPaths.feed', { number: i + 1 })"
        >
          <h4 class="q-mb-none">{{ $t('powerPaths.input', { letter }) }}</h4>
          <div v-if="sources[i]" class="row items-center q-gutter-x-sm">
            <span class="col text-break">{{ name(sources[i]) }}</span>
            <q-btn
              v-bind="button"
              flat
              :disable="busy || choosing"
              :label="$t('powerPaths.changeInput', { letter })"
              @click="source(i)"
            />
          </div>
          <template v-else>
            <div v-if="choices.length" class="row q-gutter-sm">
              <q-btn
                v-for="choice in choices"
                :key="key(choice.target)"
                v-bind="button"
                outline
                :disable="busy || choosing"
                :label="name(choice)"
                @click="source(i, choice)"
              />
            </div>
            <q-skeleton v-else-if="choosing" type="QBtn" />
            <PlacementSearch
              kind="power"
              :allowed-kinds="eligible"
              :roots="working.roots"
              :disable="busy || choosing"
              @select="source(i, fromItem($event))"
            />
          </template>
        </section>
        <section :aria-label="$t('powerPaths.boundaries.region')">
          <q-expansion-item
            ref="boundaryPanel"
            v-model="boundariesOpened"
            header-class="q-px-none"
            :label="$t('powerPaths.boundaries.title')"
          >
            <div v-if="boundariesOpened" class="q-gutter-y-sm">
              <p>{{ $t('powerPaths.boundaries.hint') }}</p>
              <PlacementSearch
                kind="power"
                :allowed-kinds="eligible"
                :roots="working.roots"
                :disable="busy || choosing"
                @select="candidate = fromItem($event)"
              />
              <q-btn
                v-bind="button"
                outline
                :disable="busy || choosing || !candidate || boundaries.length >= MAX_BOUNDARIES"
                :label="$t('powerPaths.boundaries.add')"
                @click="addBoundary"
              />
              <q-list v-if="boundaries.length" separator>
                <q-item v-for="(entry, i) in boundaries" :key="key(entry.target)" class="q-px-none">
                  <q-item-section class="text-break">{{ name(entry) }}</q-item-section>
                  <q-item-section side>
                    <q-btn
                      flat
                      dense
                      no-caps
                      color="negative"
                      :disable="busy || choosing"
                      :label="$t('powerPaths.boundaries.remove')"
                      @click="removeBoundary(i)"
                    />
                  </q-item-section>
                </q-item>
              </q-list>
            </div>
          </q-expansion-item>
        </section>
        <q-btn
          v-bind="button"
          unelevated
          :disable="busy || choosing || sources.some((item) => !item?.target)"
          :label="$t(plan ? 'powerPaths.use' : 'powerPaths.check')"
          @click="check()"
        />
        <q-banner v-if="choicesError" role="alert" rounded class="bg-negative text-white">{{
          choicesError
        }}</q-banner>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <section
          v-if="result"
          class="q-gutter-y-md"
          :aria-label="$t('powerPaths.result.region')"
          aria-live="polite"
        >
          <h4 ref="heading" tabindex="-1" class="q-mb-none text-break">{{ conclusion }}</h4>
          <p>
            {{
              $t('powerPaths.result.explained', {
                explanation,
                revision: result.revision.toString(),
              })
            }}
          </p>
          <div v-if="evidence?.powerPaths.length" class="row q-col-gutter-md">
            <section
              v-for="path in evidence.powerPaths"
              :key="path.source"
              class="col-12 col-sm-6"
              :aria-label="$t('powerPaths.result.path', { letter: LETTERS[path.source] })"
            >
              <div class="text-weight-medium">
                {{ $t('powerPaths.input', { letter: LETTERS[path.source] }) }}
              </div>
              <q-list separator>
                <q-item v-for="node in path.nodes" :key="key(node.target)" class="q-px-none">
                  <q-item-section>
                    <q-btn
                      no-caps
                      align="left"
                      color="primary"
                      :flat="!isShared(node)"
                      :outline="isShared(node)"
                      @click="inspect(node.target)"
                    >
                      <span class="column items-start text-left text-break">
                        <span>{{ name(node) }}</span>
                        <small v-if="isShared(node)">{{
                          $t('powerPaths.result.sharedDependency')
                        }}</small>
                      </span>
                    </q-btn>
                  </q-item-section>
                </q-item>
                <q-item v-if="result.state === S.UNKNOWN" class="q-px-none">
                  <q-item-section>{{ $t('powerPaths.result.unknown') }}</q-item-section>
                </q-item>
              </q-list>
            </section>
          </div>
          <p v-if="evidence?.powerPaths.length && result.state === S.SATISFIED">
            {{ $t('powerPaths.result.representative') }}
          </p>
          <q-btn
            v-if="evidence?.reason === R.SCOPE_MISMATCH"
            v-bind="button"
            outline
            :label="$t('powerPaths.boundaries.choose')"
            @click="chooseBoundaries"
          />
          <q-btn
            v-if="evidence?.target && evidence.fieldWritable && evidence.reason === R.MISSING"
            v-bind="button"
            outline
            :label="$t('powerPaths.result.correct')"
            @click="inspect(evidence.target, true)"
          />
          <p class="text-grey-8">{{ $t('powerPaths.result.transient') }}</p>
        </section>
      </div>
    </q-expansion-item>
  </q-card>
</template>
