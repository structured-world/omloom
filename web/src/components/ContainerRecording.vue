<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import Dialog from './FormDialog.vue';
import { call, model, key, identityName, requestMessage, text, display, input, AssetKind as K, type AssetRef } from './api';
import { AssetLifecycle } from '../generated/omloom/v1/contracts';
import { present } from '@/services/present';

const props = defineProps<{ anchor: model.Item }>();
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
const recordedCount = ref(0);
const lastRecorded = ref<{ workload: AssetRef; instance: AssetRef }>();
const title = computed(() => review.value?.old ? 'Record recreation' : 'Record new instance');
const sameInstance = computed(() => !!review.value?.old && key(review.value.old.target) === key(review.value.existing?.target));
const existingLifecycle = computed(() => review.value?.existing?.fields.find(field => field.name === 'lifecycle'));
const historicalInstance = computed(() => [AssetLifecycle.RETIRED, AssetLifecycle.DISPOSED].some(value => input(existingLifecycle.value) === `ASSET_LIFECYCLE_${AssetLifecycle[value]}`));
// A complete runtime identity can discover an existing instance before any new name is entered.
const recordable = computed(() => !!review.value && !!workload.value && !!runtime.value && (!!existing.value || !!name.value.trim() || (!!objectId.value.trim() && !!created.value.trim())) && !sameInstance.value && !historicalInstance.value);
let active = true;
onBeforeUnmount(() => { active = false; });
const fields = () => [['name', name.value], ['runtime_object_id', objectId.value], ['runtime_lifetime', created.value], ['image_digest', image.value]].filter((entry): entry is [string, string] => Boolean(entry[1])).map(([field, value]) => text(field, value));
const request = () => model.ContainerRecording.create(present({ source: source.value, workload: workload.value, runtime: runtime.value, existing: existing.value, fields: fields(), retireOld: retired.value }));
// Referenced peers are explicitly selected for this command. Navigation scope stays unchanged.
const context = (revision?: bigint) => model.WorkingContext.create(present({ roots: [source.value, workload.value, runtime.value, existing.value].filter((value): value is AssetRef => !!value), expected: revision }));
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
    const result = await call({ oneofKind: 'query', query: model.Query.create(present({ kinds: [choice.value === 'runtime' ? K.SOFTWARE_INSTALLATION : K.WORKLOAD], columns: ['name'], predicates: choice.value === 'runtime' ? [{field:'installation_kind',value:text('installation_kind','INSTALLATION_KIND_CONTAINER_RUNTIME')}] : [], search: search.value, limit: 25, cursor })) });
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
function invalidateMatch() { existing.value = undefined; if (review.value) delete review.value.existing; }
function clearFacts() {
  name.value = ''; objectId.value = ''; created.value = ''; image.value = ''; retired.value = false; existing.value = undefined;
}
function close() {
  if (lastRecorded.value) emit('saved', lastRecorded.value.workload, lastRecorded.value.instance);
  else emit('close');
}
async function save(next: boolean) {
  if (!review.value || busy.value) return;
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
    const selectedWorkload = workload.value;
    let instance: AssetRef;
    try {
      const result = await call({ oneofKind: 'recordContainer', recordContainer: request() }, context(review.value.revision));
      if (result.oneofKind !== 'mutation' || !result.mutation.targets[0]) throw Error('Save result unavailable.');
      instance = result.mutation.targets[0];
    } catch (failure) {
      if (!active) return;
      const meta = failure instanceof Error && 'meta' in failure ? failure.meta : undefined;
      const rejected = meta && typeof meta === 'object' && 'omloom-mutation-outcome' in meta && meta['omloom-mutation-outcome'] === 'not-committed';
      if (!rejected) clearFacts();
      review.value = undefined;
      try { await prepare(); } catch (refreshFailure) { error.value = requestMessage(refreshFailure); return; }
      error.value = rejected ? requestMessage(failure) : 'The response was interrupted. Review recent recordings and current inventory.';
      return;
    }
    if (!active) return;
    lastRecorded.value = { workload: selectedWorkload, instance };
    if (!next || recordedCount.value + 1 >= 128) { emit('saved', selectedWorkload, instance); return; }
    source.value = selectedWorkload;
    clearFacts(); review.value = undefined;
    try { await prepare(); } catch (failure) { error.value = `Instance recorded. ${requestMessage(failure)}`; return; }
    if (!active) return;
    recordedCount.value++;
    status.value = 'Instance recorded. Ready for the next instance.';
  } catch (failure) { error.value = requestMessage(failure); }
  finally { busy.value = false; }
}
onMounted(refresh);
</script>

<template><Dialog :title="title" :dismissible="!busy" @close="close"><form @submit.prevent="save(false)">
  <p v-if="status" role="status">{{ status }}</p>
  <p v-if="error" role="alert">{{ error }}</p>
  <section v-if="review?.recentRecordings.length" aria-label="Recent recordings"><h3>Recent recordings</h3>
    <ul><li v-for="item in review.recentRecordings" :key="key(item.target)">{{ identityName(item) }} <button type="button" :disabled="busy || !workload" @click="item.target && workload && emit('saved', workload, item.target)">Open recorded instance</button></li></ul>
  </section>
  <button v-if="!review && !busy" type="button" @click="refresh">Refresh context</button>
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
</form></Dialog></template>
