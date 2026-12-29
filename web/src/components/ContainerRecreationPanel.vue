<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import Dialog from './FormDialog.vue';
import { call, display, identityName, key, model, requestMessage, type AssetRef } from './api';
import { present } from '@/services/present';

const props = defineProps<{ working: model.WorkingContext; writable: boolean; visibleWorkloads: AssetRef[]; refreshCurrent: () => Promise<void> }>();
const emit = defineEmits<{ changed: []; open: [target: AssetRef]; indicators: [targets: AssetRef[], incomplete: boolean] }>();
const page = ref<model.ContainerRecreationPage>();
const pageCursor=ref<string>();
const shown = ref(false);
const busy = ref(false);
const error = ref('');
const selected = ref<model.ContainerRecreationCandidate>();
const workload = ref<AssetRef>();
const former = ref<AssetRef>();
const useExisting = ref(false);
const reviewTarget = ref<AssetRef>();
const indicatorsLoading = ref(false);
const reviewWorking = computed(() => reviewTarget.value
  ? model.WorkingContext.create({roots:[reviewTarget.value]})
  : props.working);
const association = computed(() => selected.value?.associations.find(value => key(value.workload?.target) === key(workload.value)));
let generation = 0;
let indicatorGeneration = 0;
onBeforeUnmount(() => { generation++; indicatorGeneration++; });

function clearSelection() {
  selected.value = undefined;
  workload.value = undefined;
  former.value = undefined;
  useExisting.value = false;
}
function select(candidate: model.ContainerRecreationCandidate) {
  clearSelection();
  selected.value = candidate;
  if (candidate.associations.length === 1) workload.value = candidate.associations[0]?.workload?.target;
}
async function load(cursor?: string, selectSingle = false, availability = false) {
  const current = ++generation;
  busy.value = true;
  error.value = '';
  try {
    const result = await call({ oneofKind: 'containerRecreations', containerRecreations: model.ContainerRecreationQuery.create(present({cursor,pageSize:availability?1:undefined})) }, model.WorkingContext.create(present({...reviewWorking.value, expected: undefined})));
    if (current !== generation) return;
    if (result.oneofKind !== 'containerRecreationPage') throw Error('Discovery review is unavailable.');
    clearSelection();
    page.value = result.containerRecreationPage;
    pageCursor.value=cursor;
    if (selectSingle && page.value.candidates.length===1 && !page.value.next && page.value.candidates[0]) select(page.value.candidates[0]);
  } catch (failure) {
    if (current !== generation) return;
    clearSelection();
    page.value = undefined;
    pageCursor.value=undefined;
    error.value = requestMessage(failure);
  } finally {
    if(current===generation){
      busy.value=false;
      if(availability&&!shown.value&&page.value&&props.working.expected!==undefined&&page.value.revision<props.working.expected)void loadAvailability();
    }
  }
}
function loadAvailability(){return load(undefined,false,true);}
async function loadIndicators() {
  const current=++indicatorGeneration;
  const roots=props.visibleWorkloads;
  if(!roots.length){emit('indicators',[],false);indicatorsLoading.value=false;return;}
  indicatorsLoading.value=true;
  try{
    const result=await call({oneofKind:'containerRecreations',containerRecreations:model.ContainerRecreationQuery.create({indicatorsOnly:true})},model.WorkingContext.create({roots}));
    if(current!==indicatorGeneration)return;
    if(result.oneofKind!=='containerRecreationPage')throw Error('Discovery indicators are unavailable.');
    emit('indicators',result.containerRecreationPage.indicatedWorkloads,!!result.containerRecreationPage.next);
  }catch{
    if(current===indicatorGeneration)emit('indicators',[],true);
  }finally{if(current===indicatorGeneration)indicatorsLoading.value=false;}
}
function chooseWorkload(target?: AssetRef) {
  workload.value = target;
  former.value = undefined;
}
function interruptedRecording(failure:unknown):boolean {
  if(!(failure instanceof Error)||!('code' in failure))return false;
  const meta='meta' in failure?failure.meta:undefined;
  if(meta&&typeof meta==='object'&&'omloom-mutation-outcome' in meta)return false;
  return ['INTERNAL','UNAVAILABLE','DEADLINE_EXCEEDED','DATA_LOSS'].some(code=>code===failure.code);
}
async function decide(dismiss: boolean, next = false) {
  const candidate = selected.value;
  const revision = page.value?.revision;
  if (!candidate || revision === undefined || busy.value || (!dismiss && !workload.value)) return;
  const current = generation;
  busy.value = true;
  error.value = '';
  const working = model.WorkingContext.create({...reviewWorking.value, expected: revision});
  const command: model.Request['command']=dismiss
      ? {oneofKind:'dismissContainerRecreation', dismissContainerRecreation:model.DismissContainerRecreation.create({candidate:candidate.id})}
      : {oneofKind:'recordContainer', recordContainer:model.ContainerRecording.create(present({
        discoveryCandidate:candidate.id, source:former.value ?? workload.value,
        workload:workload.value, retireOld:!!former.value,
        existing:useExisting.value ? candidate.existing?.target : undefined,
      }))};
  try {
    let result:Awaited<ReturnType<typeof call>>;
    try { result=await call(command,working); }
    catch(failure){
      if(dismiss||current!==generation||!interruptedRecording(failure))throw failure;
      // The server owns exact replay. Retry the same physical RPC only while
      // this submission is active; a new revision would be a different action.
      result=await call(command,working);
    }
    if (result.oneofKind !== 'mutation') throw Error('The review result is unavailable.');
    if (current !== generation) {
      // The inventory remains owned by the parent even after this panel unmounts.
      void props.refreshCurrent();
      return;
    }
    const target = result.mutation.targets[0];
    clearSelection();
    if (!dismiss && !next && target) { shown.value = false; emit('open',target); }
    emit('changed');
    await load();
    if (current + 1 === generation && next && page.value?.candidates[0]) select(page.value.candidates[0]);
  } catch (failure) {
    if(interruptedRecording(failure))void props.refreshCurrent();
    if (current !== generation) return;
    clearSelection();
    await load();
    if (current + 1 === generation) error.value = requestMessage(failure);
  } finally { if (current === generation) busy.value = false; }
}
watch([() => props.working.roots.map(key).join('|'), () => key(props.working.focus)], () => {
  shown.value = false;
  reviewTarget.value=undefined;
  clearSelection();
  page.value = undefined;
  pageCursor.value=undefined;
  void loadAvailability();
}, {immediate:true});
watch([() => props.visibleWorkloads, () => props.working.expected], ([targets],previous) => {
  if(targets.map(key).join('|')!==previous?.[0]?.map(key).join('|'))emit('indicators',[],false);
  if(previous?.length&&!shown.value)void loadAvailability();
  void loadIndicators();
},{immediate:true});
function showFor(target:AssetRef) {
  const selectSingle=!busy.value&&!indicatorsLoading.value;
  reviewTarget.value=target;
  shown.value=true;
  clearSelection();
  page.value=undefined;
  pageCursor.value=undefined;
  void load(undefined,selectSingle);
}
function closeReview() {
  shown.value=false;
  clearSelection();
  reviewTarget.value=undefined;
  page.value=undefined;
  pageCursor.value=undefined;
  void loadAvailability();
}
function openReview(){shown.value=true;void load();}
defineExpose({showFor});
</script>

<template>
  <button v-if="error&&!shown" type="button" :disabled="busy" @click="openReview">Retry discovery review</button>
  <button v-else-if="page?.candidates.length || page?.next || pageCursor" type="button" @click="openReview">Changes to clarify</button>
  <Dialog v-if="shown" title="Discovered container changes" :dismissible="!busy" @close="closeReview">
    <p v-if="error" role="alert">{{ error }}</p>
    <button v-if="error&&!busy" type="button" @click="load()">Retry review</button>
    <p v-if="busy" role="status">Loading current review</p>
    <template v-if="!selected">
      <p v-if="!page?.candidates.length && !busy">No current permitted proposals on this page.</p>
      <ul><li v-for="candidate in page?.candidates" :key="candidate.id">
        <button type="button" :disabled="busy" @click="select(candidate)">Possible recreation: {{ display(candidate.fields.find(field=>field.name==='name')) }}</button>
        <small> · {{ identityName(candidate.runtime) }} · {{ candidate.source }} · {{ new Date(Number(candidate.observedAt)).toLocaleString() }}</small>
      </li></ul>
      <button v-if="page?.next" type="button" :disabled="busy" @click="load(page.next)">More</button>
      <button v-if="pageCursor" type="button" :disabled="busy" @click="load()">First page</button>
    </template>
    <template v-else>
      <h3>Reported instance</h3>
      <p>Runtime: {{ identityName(selected.runtime) }}</p>
      <p>Source: {{ selected.source }} · {{ new Date(Number(selected.observedAt)).toLocaleString() }}</p>
      <dl><template v-for="field in selected.fields" :key="field.name"><dt>{{ field.name.replaceAll('_',' ') }}</dt><dd>{{ display(field) }}</dd></template></dl>
      <p v-if="!selected.associations.length" class="hint">Too many possible associations to review here. Narrow the selection or record the instance from its workload.</p>
      <fieldset v-else :disabled="busy"><legend>Workload association</legend>
        <div v-for="option in selected.associations" :key="key(option.workload?.target)">
          <label><input type="radio" name="recreation-workload" :checked="key(workload)===key(option.workload?.target)" @change="chooseWorkload(option.workload?.target)">{{ identityName(option.workload) }}</label>
          <ul><li v-for="reason in option.reasons" :key="reason">{{ reason }}</li></ul>
        </div>
      </fieldset>
      <fieldset v-if="association" :disabled="busy"><legend>Former instances</legend>
        <label><input type="radio" name="former-instance" :checked="!former" @change="former=undefined">Leave all unchanged</label>
        <div v-for="item in association.formerInstances" :key="key(item.target)">
          <label><input type="radio" name="former-instance" :checked="key(former)===key(item.target)" @change="former=item.target">Record {{ identityName(item) }} as retired</label>
          <dl><template v-for="field in item.fields.filter(value=>value.name!=='name')" :key="field.name"><dt>{{ field.name.replaceAll('_',' ') }}</dt><dd>{{ display(field) }}</dd></template></dl>
        </div>
      </fieldset>
      <label v-if="selected.existing"><input v-model="useExisting" type="checkbox" :disabled="busy">Use existing instance {{ identityName(selected.existing) }}</label>
      <p class="hint">Records the observed instance and selected associations. No runtime action is executed.</p>
      <footer>
        <button type="button" :disabled="busy" @click="clearSelection()">Leave for later</button>
        <button v-if="selected.dismissAllowed" type="button" :disabled="busy" @click="decide(true)">Not this association</button>
        <button v-if="writable" type="button" :disabled="busy || !association || (!!selected.existing && !useExisting)" @click="decide(false,true)">Confirm and next</button>
        <button v-if="writable" type="button" class="primary" :disabled="busy || !association || (!!selected.existing && !useExisting)" @click="decide(false)">Confirm</button>
      </footer>
    </template>
  </Dialog>
</template>
