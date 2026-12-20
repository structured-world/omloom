<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import Dialog from './Dialog.vue';
import { call, model, key, identityName, requestMessage, text, display, input, AssetKind as K, type AssetRef } from './api';
import { AssetLifecycle } from '../src/generated/omloom/v1/contracts';

const props = defineProps<{ anchor: model.Item; actor: string }>();
const emit = defineEmits<{ close: []; saved: [workload: AssetRef, instance: AssetRef]; inspect: [workload: AssetRef] }>();
const source = ref(props.anchor.target);
const review = ref<model.ContainerRecordingReview>();
const workload = ref<AssetRef>();
const runtime = ref<AssetRef>();
const existing = ref<AssetRef>();
const name = ref(''), objectId = ref(''), created = ref(''), image = ref('');
const retired = ref(false), busy = ref(false), error = ref(''), status = ref('');
const choice = ref<'workload' | 'runtime'>();
const search = ref(''), options = ref(model.Page.create());
type RecordingAttempt = { request: model.Request; next: boolean; accepted?: AssetRef };
const pending = ref<RecordingAttempt>();
const unavailable = ref(false);
const recordedCount = ref(0);
const lastRecorded = ref<{ workload: AssetRef; instance: AssetRef }>();
const storageKey = `omloom-container-recording/${encodeURIComponent(props.actor)}/${key(props.anchor.target)}`;
const title = computed(() => review.value?.old ? 'Record recreation' : 'Record new instance');
const sameInstance = computed(() => !!review.value?.old && key(review.value.old.target) === key(review.value.existing?.target));
const existingLifecycle = computed(() => review.value?.existing?.fields.find(field => field.name === 'lifecycle'));
const historicalInstance = computed(() => [AssetLifecycle.RETIRED, AssetLifecycle.DISPOSED].some(value => input(existingLifecycle.value) === `ASSET_LIFECYCLE_${AssetLifecycle[value]}`));
// A complete runtime identity can discover an existing instance before any new name is entered.
const recordable = computed(() => !!review.value && !!workload.value && !!runtime.value && (!!existing.value || !!name.value.trim() || (!!objectId.value.trim() && !!created.value.trim())) && !sameInstance.value && !historicalInstance.value);
let active = true;
onBeforeUnmount(() => { active = false; });
const fields = () => [['name', name.value], ['runtime_object_id', objectId.value], ['runtime_lifetime', created.value], ['image_digest', image.value]].filter((entry): entry is [string, string] => Boolean(entry[1])).map(([field, value]) => text(field, value));
const request = () => model.ContainerRecording.create({ source: source.value, workload: workload.value, runtime: runtime.value, existing: existing.value, fields: fields(), retireOld: retired.value });
// Referenced peers are explicitly selected for this command. Navigation scope stays unchanged.
const context = (revision?: bigint) => model.WorkingContext.create({ roots: [source.value, workload.value, runtime.value, existing.value].filter((value): value is AssetRef => !!value), expected: revision });
function nameOf(item?: model.Item) { return item ? identityName(item) : 'Not established'; }

async function prepare() {
  const result = await call({ oneofKind: 'prepareContainerRecording', prepareContainerRecording: request() }, context());
  if (result.oneofKind !== 'containerRecordingReview') throw Error('Recording context is unavailable.');
  review.value = result.containerRecordingReview;
  workload.value = review.value.workload?.target;
  runtime.value = review.value.runtime?.target;
  if (key(existing.value) !== key(review.value.existing?.target)) existing.value = undefined;
  if (!review.value.retireAllowed) retired.value = false;
}
async function refresh() {
  busy.value = true; error.value = '';
  try { await prepare(); } catch (failure) { error.value = requestMessage(failure); }
  finally { busy.value = false; }
}
async function find(cursor?: string) {
  busy.value = true; error.value = '';
  try {
    const result = await call({ oneofKind: 'query', query: model.Query.create({ kinds: [choice.value === 'runtime' ? K.SOFTWARE_INSTALLATION : K.WORKLOAD], columns: ['name'], predicates: choice.value === 'runtime' ? [{field:'installation_kind',value:text('installation_kind','INSTALLATION_KIND_CONTAINER_RUNTIME')}] : [], search: search.value, limit: 25, cursor }) });
    if (result.oneofKind !== 'page') throw Error('Resource choices are unavailable.');
    options.value = result.page;
  } catch (failure) { error.value = requestMessage(failure); }
  finally { busy.value = false; }
}
async function choose(item: model.Item) {
  if (choice.value === 'runtime') runtime.value = item.target; else workload.value = item.target;
  existing.value = undefined; choice.value = undefined;
  await refresh();
}
function startChoice(kind: 'workload' | 'runtime') {
  choice.value = kind; search.value = ''; options.value = model.Page.create(); void find();
}
function invalidateMatch() { existing.value = undefined; if (review.value) review.value.existing = undefined; }
function restoreDraft(command: model.ContainerRecording) {
  source.value = command.source; workload.value = command.workload; runtime.value = command.runtime; existing.value = command.existing; retired.value = command.retireOld;
  const value = (field: string) => { const entry = command.fields.find(item => item.name === field)?.value; return entry?.oneofKind === 'text' ? entry.text : ''; };
  name.value = value('name'); objectId.value = value('runtime_object_id'); created.value = value('runtime_lifetime'); image.value = value('image_digest');
}
function encodeAttempt(attempt: RecordingAttempt) {
  return JSON.stringify({ request: model.Request.toJson(attempt.request), next: attempt.next });
}
function decodeAttempt(raw: string): RecordingAttempt {
  const saved = JSON.parse(raw);
  const request = model.Request.fromJson(saved.request);
  if (request.command.oneofKind !== 'recordContainer' || typeof saved.next !== 'boolean') throw Error('The saved recording is unavailable.');
  return { request, next: saved.next };
}
async function clearAttempt(attempt: RecordingAttempt) {
  const encoded = encodeAttempt(attempt);
  await navigator.locks.request(storageKey, () => {
    if (localStorage.getItem(storageKey) === encoded) localStorage.removeItem(storageKey);
    if (sessionStorage.getItem(storageKey) === encoded) sessionStorage.removeItem(storageKey);
  });
  pending.value = undefined; unavailable.value = false;
}
async function send(retry: boolean) {
  const attempt = pending.value;
  if (!attempt || attempt.request.command.oneofKind !== 'recordContainer') return;
  const command = attempt.request.command.recordContainer;
  busy.value = true; error.value = '';
  try {
    if (!command.workload) throw Error('Save result unavailable.');
    if (!attempt.accepted) {
      const result = await call({ oneofKind: 'recordContainer', recordContainer: { ...command, recoverRejection: retry } }, attempt.request.working);
      if (result.oneofKind !== 'mutation' || !result.mutation.targets[0]) throw Error('Save result unavailable.');
      if (!active) return;
      attempt.accepted = result.mutation.targets[0];
    }
    const instance = attempt.accepted;
    lastRecorded.value = {workload:command.workload, instance};
    if (!attempt.next || recordedCount.value + 1 >= 128) { await clearAttempt(attempt); emit('saved', command.workload, instance); return; }
    source.value = command.workload; workload.value = command.workload; runtime.value = command.runtime;
    name.value = ''; objectId.value = ''; created.value = ''; image.value = ''; retired.value = false; existing.value = undefined;
    try { await prepare(); } catch (failure) { error.value = `Instance recorded. ${requestMessage(failure)}`; return; }
    if (!active) return;
    await clearAttempt(attempt);
    recordedCount.value++;
    status.value = 'Instance recorded. Ready for the next instance.';
  } catch (failure) {
    const meta = failure instanceof Error && 'meta' in failure ? failure.meta : undefined;
    const outcome = meta && typeof meta === 'object' && 'omloom-mutation-outcome' in meta ? meta['omloom-mutation-outcome'] : undefined;
    if (!active) return;
    // Another tab may already be retrying this attempt. Only an attempt-level
    // rejection releases the shared draft.
    if (outcome === 'attempt-not-committed') {
      await clearAttempt(attempt);
      restoreDraft(command);
      try { await prepare(); } catch { /* The original draft remains available for correction. */ }
      error.value = `${requestMessage(failure)} Your draft is retained.`;
    } else {
      unavailable.value = outcome === 'unavailable';
      error.value = `Save outcome is unconfirmed. ${requestMessage(failure)}`;
    }
  } finally { busy.value = false; }
}
async function finishAccepted() {
  const attempt = pending.value;
  if (!attempt?.accepted || attempt.request.command.oneofKind !== 'recordContainer' || !attempt.request.command.recordContainer.workload) return;
  busy.value = true; error.value = '';
  try {
    await clearAttempt(attempt);
    if (active) emit('saved', attempt.request.command.recordContainer.workload, attempt.accepted);
  } catch (failure) { error.value = requestMessage(failure); }
  finally { busy.value = false; }
}
function inspectWorkload() {
  if (pending.value?.request.command.oneofKind === 'recordContainer' && pending.value.request.command.recordContainer.workload) emit('inspect', pending.value.request.command.recordContainer.workload);
}
async function recordSeparate() {
  const attempt = pending.value;
  if (!unavailable.value || !attempt || attempt.request.command.oneofKind !== 'recordContainer' || !attempt.request.command.recordContainer.workload) return;
  const command = attempt.request.command.recordContainer;
  busy.value = true;
  try {
    await clearAttempt(attempt);
    source.value = command.workload; workload.value = command.workload; runtime.value = command.runtime;
    name.value = ''; objectId.value = ''; created.value = ''; image.value = ''; retired.value = false; existing.value = undefined;
    await prepare();
    status.value = 'Recording a separate instance. The earlier result remains unavailable.'; error.value = '';
  } catch (failure) { error.value = requestMessage(failure); }
  finally { busy.value = false; }
}
function close() {
  if (!pending.value && lastRecorded.value) emit('saved', lastRecorded.value.workload, lastRecorded.value.instance);
  else emit('close');
}
async function save(next: boolean) {
  if (!review.value || pending.value || busy.value) return;
  busy.value = true; error.value = ''; status.value = '';
  const previous = review.value.revision;
  try {
    await prepare();
    if (!active) return;
    if (review.value.revision !== previous) { error.value = 'Inventory changed. Review the current context and save again.'; return; }
    if (sameInstance.value) { error.value = 'This is the former instance’s runtime identity. A restart does not create a new container.'; return; }
    if (historicalInstance.value) { error.value = 'The matching instance is recorded as retired or disposed. Correct its lifecycle if it is in use.'; return; }
    if (review.value.existing && !existing.value) { error.value = 'This runtime identity is already recorded. Review the existing instance below.'; return; }
    if (!workload.value || !runtime.value || (!existing.value && !name.value.trim())) throw Error('Select the workload and runtime and enter a name for a new instance.');
    const attempt = { request: model.Request.create({ command: { oneofKind: 'recordContainer', recordContainer: request() }, working: context(review.value.revision) }), next };
    const stored = await navigator.locks.request(storageKey, () => {
      const current = sessionStorage.getItem(storageKey) ?? localStorage.getItem(storageKey);
      if (current) { pending.value = decodeAttempt(current); sessionStorage.setItem(storageKey,current); return false; }
      const encoded = encodeAttempt(attempt);
      sessionStorage.setItem(storageKey,encoded); localStorage.setItem(storageKey,encoded); pending.value = attempt; return true;
    });
    if (!stored) { error.value = 'An earlier save is awaiting its result. Check it before continuing.'; return; }
    await send(false);
    if (pending.value) await send(true);
  } catch (failure) { error.value = requestMessage(failure); }
  finally { busy.value = false; }
}
onMounted(async () => {
  try {
    const raw = sessionStorage.getItem(storageKey) ?? localStorage.getItem(storageKey);
    if (raw) {
      const attempt = decodeAttempt(raw);
      if (attempt.request.command.oneofKind !== 'recordContainer') throw Error('The saved recording is unavailable.');
      sessionStorage.setItem(storageKey,raw);
      pending.value = attempt;
      restoreDraft(attempt.request.command.recordContainer);
      await send(true);
      return;
    }
    await refresh();
  } catch (failure) { error.value = requestMessage(failure); }
});
</script>

<template><Dialog :title="title" :dismissible="!busy" @close="close"><form @submit.prevent="save(false)">
  <p v-if="status" role="status">{{ status }}</p>
  <p v-if="error" role="alert">{{ error }}</p>
  <template v-if="pending"><p role="status">{{ pending.accepted ? 'Instance recorded. You can finish or prepare the next entry.' : 'Checking the original recording. A new instance will not be submitted.' }}</p>
    <template v-if="unavailable"><p>The earlier result is unavailable. Inspect the workload to find an already recorded instance. You can also record a separate instance if you know it is different.</p><button type="button" :disabled="busy" @click="inspectWorkload">Review current workload</button><button type="button" :disabled="busy" @click="recordSeparate">Record a separate instance</button></template>
    <footer><button v-if="pending.accepted" type="button" :disabled="busy" @click="finishAccepted">Finish</button><button v-else type="button" :disabled="busy" @click="emit('close')">Close</button><button type="button" :disabled="busy" class="primary" @click="send(true)">{{ pending.accepted ? 'Retry next entry' : 'Retry check' }}</button></footer>
  </template>
  <template v-else>
    <fieldset :disabled="busy"><legend>Recording context</legend>
      <p>Workload: <strong>{{ nameOf(review?.workload) }}</strong> <button v-if="!review?.workload" type="button" @click="startChoice('workload')">Choose workload</button></p>
      <p>Runtime: <strong>{{ nameOf(review?.runtime) }}</strong> <button type="button" @click="startChoice('runtime')">{{ review?.runtime ? 'Change runtime' : 'Choose runtime' }}</button></p>
      <p v-if="review?.old">Former instance: <strong>{{ nameOf(review.old) }}</strong></p>
      <div v-if="choice"><label>Find {{ choice }}<input v-model="search" maxlength="256" @keydown.enter.prevent="find()"></label><button type="button" @click="find()">Search</button>
        <ul><li v-for="item in options.items" :key="key(item.target)">{{ identityName(item) }} <small>{{ item.target?.assetId.slice(-8) }}</small> <button type="button" @click="choose(item)">Use {{ identityName(item) }}</button></li></ul>
        <button v-if="options.next" type="button" @click="find(options.next)">More results</button><button type="button" @click="choice=undefined">Cancel selection</button>
      </div>
    </fieldset>
    <fieldset :disabled="busy"><legend>Actual new instance</legend>
      <label>Name<input v-model="name" maxlength="160" @input="invalidateMatch()"></label>
      <label>Runtime object ID (optional)<input v-model="objectId" maxlength="256" @input="invalidateMatch()"></label>
      <label>Created at or lifetime evidence (optional)<input v-model="created" maxlength="256" @input="invalidateMatch()"></label>
      <label>Image digest (optional)<input v-model="image" maxlength="71" @input="invalidateMatch()"></label>
      <p v-if="!objectId || !created" class="hint">Incomplete runtime identity can be recorded. A separately entered duplicate may be indistinguishable.</p>
      <label v-if="review?.retireAllowed" class="check"><input v-model="retired" type="checkbox">Record former instance as retired</label>
      <div v-if="review?.existing"><p>Existing instance: <strong>{{ nameOf(review.existing) }}</strong> · {{ review.existing.target?.assetId.slice(-8) }}</p><p>Recorded lifecycle: {{ display(existingLifecycle) || 'Not established' }}</p><button v-if="historicalInstance && review.existing.target" type="button" @click="emit('inspect',review.existing.target)">Open historical instance</button><label v-else-if="!sameInstance" class="check"><input type="checkbox" :checked="!!existing" @change="existing=($event.target as HTMLInputElement).checked?review?.existing?.target:undefined">Use this existing instance and retain its recorded fields</label></div>
    </fieldset>
    <section aria-label="Recording summary"><h3>Save summary</h3><p v-if="historicalInstance">Review the matching historical instance before recording a current replacement.</p><p v-else>{{ existing ? 'Bind the reviewed existing instance' : 'Create a new instance' }} in {{ nameOf(review?.workload) }} on {{ nameOf(review?.runtime) }}. {{ retired ? 'Record the former instance as retired.' : 'Leave any former instance unchanged.' }}</p><p class="hint">Records inventory only. No container is started, stopped or removed.</p></section>
    <footer><button type="button" :disabled="busy" @click="close">{{ lastRecorded?'Finish':'Cancel' }}</button><button type="button" :disabled="busy || !recordable" @click="save(true)">Record and next</button><button class="primary" :disabled="busy || !recordable">Save</button></footer>
  </template>
</form></Dialog></template>
