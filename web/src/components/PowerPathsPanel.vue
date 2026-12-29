<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { call, model, AssetKind as K, key, input, requestMessage, isAccessFailure, type AssetRef } from './api';
import PlacementSearch from './PlacementSearch.vue';
import { present } from '@/services/present';

const props = defineProps<{ target: AssetRef; working: model.WorkingContext; anchor?: model.Item; plan?: boolean; restore?: model.EvaluateRequirements | undefined }>();
const emit = defineEmits<{ configure: [query: model.EvaluateRequirements]; remember: [query?: model.EvaluateRequirements]; inspect: [target: AssetRef, correct: boolean] }>();
const R = model.RequirementReason;
const S = model.RequirementState;
const eligible = [K.POWER_FEED, K.PORT, K.DEVICE, K.PHYSICAL_COMPONENT];
type Resource = model.PowerPathResource;
const sources = ref<(Resource | undefined)[]>([undefined, undefined]);
const boundaries = ref<Resource[]>([]);
const choices = ref<Resource[]>([]);
const candidate = ref<Resource>();
const busy = ref(false), choosing = ref(false), error = ref('');
const choicesError = ref('');
const result = ref<model.RequirementEvaluation>();
const panel = ref<HTMLDetailsElement>();
const heading = ref<HTMLElement>();
const boundaryPanel = ref<HTMLDetailsElement>();
const evidence = computed(() => result.value?.results[0]);
const shared = computed(() => evidence.value?.state === S.FAILED ? evidence.value.target : undefined);
const duplicateInput = computed(() => !!sources.value[0]?.target && key(sources.value[0]?.target) === key(sources.value[1]?.target));
let active: AbortController | undefined;
let choicesRequest: AbortController | undefined;
let initialized = false;

function name(resource?: Resource) {
  return resource?.name || (resource?.target ? `Resource ${resource.target.assetId.slice(-8)}` : 'Unknown input');
}
function fromItem(item?: model.Item): Resource | undefined {
  return item?.target ? present({ target: item.target, name: input(item.fields.find(field => field.name === 'name')) || undefined }) : undefined;
}
function changed() {
  active?.abort(); active = undefined;
  busy.value = false; result.value = undefined; error.value = '';
  emit('remember');
}
function source(index: number, item?: Resource) { sources.value[index] = item; changed(); }
function boundary() {
  if (!candidate.value?.target || boundaries.value.some(item => key(item.target) === key(candidate.value?.target))) return;
  boundaries.value.push(candidate.value); changed();
}
function currentQuery() {
  return model.EvaluateRequirements.create({ anchor: props.target, root: 0, nodes: [{ expression: { oneofKind: 'powerPaths', powerPaths: { sources: sources.value.map(item => item!.target!), boundaries: boundaries.value.map(item => item.target!) } } }] });
}
function restoreLabels(paths: model.PowerPathWitness[]) {
  for (const resource of paths.flatMap(path => path.nodes)) {
    for (const selected of [...sources.value, ...boundaries.value]) {
      if (!selected || key(selected.target) !== key(resource.target)) continue;
      if (resource.name === undefined) delete selected.name;
      else selected.name = resource.name;
    }
  }
}
function forgetLabels() {
  for (const selected of [...sources.value, ...boundaries.value]) if (selected) delete selected.name;
  choices.value = [];
  choicesRequest?.abort(); choicesRequest = undefined; choosing.value = false; initialized = false;
}
async function check(restoreFocus = false) {
  active?.abort(); result.value = undefined; error.value = '';
  if (!sources.value.every(item => item?.target)) return;
  const query = currentQuery();
  if (props.plan) { emit('configure', query); return; }
  const request = new AbortController(); active = request; busy.value = true;
  emit('remember', query);
  try {
    const response = await call({ oneofKind: 'evaluateRequirements', evaluateRequirements: query }, model.WorkingContext.create(present({ ...props.working, expected: undefined })), request.signal);
    if (active !== request || request.signal.aborted) return;
    if (response.oneofKind !== 'requirementEvaluation') throw Error('Power path result unavailable.');
    if (props.working.expected !== undefined && response.requirementEvaluation.revision < props.working.expected) throw Error('Inventory changed. Check the recorded paths again.');
    result.value = response.requirementEvaluation;
    if (evidence.value?.reason === R.RESTRICTED) forgetLabels();
    restoreLabels(evidence.value?.powerPaths ?? []);
    if (restoreFocus) { await nextTick(); if (active === request) heading.value?.focus(); }
  } catch (failure) {
    if (active === request) {
      if (isAccessFailure(failure)) forgetLabels();
      error.value = requestMessage(failure);
    }
  }
  finally { if (active === request) { active = undefined; busy.value = false; } }
}
async function initialize() {
  if (initialized || choicesRequest || props.plan) return;
  choicesError.value = '';
  if (props.anchor?.kind === K.POWER_FEED) {
    initialized = true;
    if (!sources.value[0]) sources.value[0] = fromItem(props.anchor);
    return;
  }
  const request = new AbortController(); choicesRequest = request; choosing.value = true;
  try {
    const reply = await call({ oneofKind: 'read', read: model.Read.create({ target: props.target, powerInputs: true }) }, model.WorkingContext.create(present({ ...props.working, expected: undefined })), request.signal);
    if (choicesRequest !== request || request.signal.aborted) return;
    if (reply.oneofKind !== 'detail' || !reply.detail.powerInputs) throw Error('Recorded input choices unavailable.');
    choices.value = reply.detail.powerInputs.inputs;
    initialized = true;
    if (reply.detail.powerInputs.complete && choices.value.length === 2 && !sources.value.some(Boolean)) sources.value = [...choices.value];
  } catch (failure) { if (choicesRequest === request) choicesError.value = requestMessage(failure); }
  finally { if (choicesRequest === request) { choicesRequest = undefined; choosing.value = false; } }
}
function reset() {
  active?.abort(); choicesRequest?.abort(); active = undefined; choicesRequest = undefined;
  sources.value = [undefined, undefined]; boundaries.value = []; choices.value = [];
  candidate.value = undefined; initialized = false; choosing.value = false; choicesError.value = ''; changed();
  if (panel.value?.open) void initialize();
}
watch(() => key(props.target) + props.working.roots.map(key).join('|'), reset);
onBeforeUnmount(() => { active?.abort(); choicesRequest?.abort(); active = undefined; choicesRequest = undefined; });
onMounted(() => {
  const expression = props.restore?.nodes[0]?.expression;
  if (expression?.oneofKind !== 'powerPaths') return;
  sources.value = expression.powerPaths.sources.map(target => ({ target }));
  boundaries.value = expression.powerPaths.boundaries.map(target => ({ target }));
  if (panel.value) panel.value.open = true;
  void initialize();
  void check(true);
});
const explanation = computed(() => {
  switch (evidence.value?.reason) {
    case R.MISSING: return 'The recorded upstream source list is incomplete. Correct the missing facts and check again.';
    case R.SCOPE_MISMATCH: return 'A terminal boundary is missing or cuts a recorded upstream dependency.';
    case R.CYCLE: return 'A recorded supply dependency returns to an earlier node. Separation cannot be established.';
    case R.RESTRICTED: return 'Some required evidence is unavailable in this access context.';
    case R.UNSUPPORTED: return 'The recorded path contains an unsupported resource kind.';
    case R.INCOMPLETE: return 'The bounded comparison could not evaluate all required branches. Narrow the question.';
    case R.MISMATCH: return duplicateInput.value ? 'The same exact input was selected twice.' : 'Both inputs reach the same recorded dependency.';
    case R.MATCH: return 'All required recorded branches were evaluated within the selected terminal boundaries.';
    default: return 'The available evidence does not establish separation.';
  }
});
const sharedName = computed(() => name(evidence.value?.powerPaths.flatMap(path => path.nodes).find(node => key(node.target) === key(shared.value))));
function inspect(target: AssetRef | undefined, correct = false) { if (target) emit('inspect', target, correct); }
function chooseBoundaries() {
  if (!boundaryPanel.value) return;
  boundaryPanel.value.open = true;
  boundaryPanel.value.querySelector('summary')?.focus();
}
</script>
<template>
  <details ref="panel" class="power-paths" aria-label="Recorded power paths" @toggle="panel?.open && initialize()">
    <summary>{{ plan ? 'Configure a power path postcondition' : 'Compare recorded power paths' }}</summary>
    <p>Compare recorded upstream dependencies of two inputs. A known shared dependency needs no terminal boundary. This check does not certify live supply, surviving capacity or electrical safety.</p>
    <fieldset :disabled="busy || choosing">
      <legend>Selected power paths</legend>
      <section v-for="(selected, i) in sources" :key="i" :aria-label="`Input feed ${i+1}`">
        <h4>Input {{ i === 0 ? 'A' : 'B' }}</h4>
        <template v-if="selected"><p>{{ name(selected) }}</p><button type="button" @click="source(i)">Change input {{ i === 0 ? 'A' : 'B' }}</button></template>
        <template v-else>
          <div v-if="choices.length" class="actions"><button v-for="choice in choices" :key="key(choice.target)" type="button" @click="source(i, choice)">{{ name(choice) }}</button></div>
          <PlacementSearch kind="power" :allowed-kinds="eligible" :roots="working.roots" @select="source(i, fromItem($event))" />
        </template>
      </section>
      <section aria-label="Terminal power boundaries"><details ref="boundaryPanel">
        <summary>Where the check ends</summary>
        <p>To establish separation, select the terminal sources and record complete upstream paths.</p>
        <PlacementSearch kind="power" :allowed-kinds="eligible" :roots="working.roots" @select="candidate = fromItem($event)" />
        <button type="button" :disabled="!candidate || boundaries.length === 8" @click="boundary">Add terminal boundary</button>
        <ul><li v-for="(entry,i) in boundaries" :key="key(entry.target)">{{ name(entry) }} <button type="button" @click="boundaries.splice(i,1);changed()">Remove boundary</button></li></ul>
      </details></section>
      <button type="button" :disabled="busy || sources.some(item => !item?.target)" @click="check()">{{ plan ? 'Use power path postcondition' : 'Check power path separation' }}</button>
    </fieldset>
    <p v-if="choicesError" role="alert">{{ choicesError }}</p>
    <p v-if="error" role="alert">{{ error }}</p>
    <section v-if="result" aria-label="Power path result" aria-live="polite">
      <h4 ref="heading" tabindex="-1">{{ result.state === S.SATISFIED ? 'Recorded paths are separate up to these boundaries' : shared ? `Both inputs depend on ${sharedName}` : 'Power path separation is not established' }}</h4>
      <p>{{ explanation }} · Inventory revision {{ result.revision.toString() }}</p>
      <div v-if="evidence?.powerPaths.length" class="power-witnesses">
        <section v-for="path in evidence.powerPaths" :key="path.source" :aria-label="`Input ${path.source === 0 ? 'A' : 'B'} path`">
          <h5>Input {{ path.source === 0 ? 'A' : 'B' }}</h5>
          <ol><li v-for="node in path.nodes" :key="key(node.target)"><button type="button" :class="{ 'shared-dependency': shared && key(node.target) === key(shared) }" @click="inspect(node.target)">{{ name(node) }}<small v-if="shared && key(node.target) === key(shared)">Shared dependency</small></button></li>
          <li v-if="result.state === S.UNKNOWN">Further evidence is unknown</li></ol>
        </section>
      </div>
      <p v-if="evidence?.powerPaths.length && result.state === S.SATISFIED">Representative paths. The check evaluated all required branches.</p>
      <button v-if="evidence?.reason === R.SCOPE_MISMATCH" type="button" @click="chooseBoundaries">Choose terminal boundaries</button>
      <button v-if="evidence?.target && evidence.fieldWritable && evidence.reason === R.MISSING" type="button" @click="inspect(evidence.target, true)">Correct recorded facts</button>
      <p>This transient assessment grants no authority and confirms no live connectivity.</p>
    </section>
  </details>
</template>
