<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, reactive, ref } from 'vue';
import Dialog from './FormDialog.vue';
import { Field as WireField } from '../generated/omloom/v1/contracts';
import { call, display, input, key, model, requestMessage, typedField, type AssetRef, type Field } from './api';
import { present } from '@/services/present';

const props = defineProps<{ account?: AssetRef | undefined; target?: AssetRef | undefined; working: model.WorkingContext; actor: string; definitions: model.Definition[] }>();
const emit = defineEmits<{ close: []; saved: [result: model.OwnerRequestState]; recovered: [result: model.OwnerRequestState] }>();
const account = ref(props.account), target = ref(props.target);
const preparation = ref<model.OwnerRequestPreparation>();
const choiceCursor = ref<string>();
const proposed = reactive<Record<string, { mode: 'preserve' | 'set' | 'clear'; value: string }>>({});
const deadline = ref('');
const error = ref(''), busy = ref(false), uncertain = ref(false);
const reviewUnconfirmed = ref(false), attemptMissing = ref(false);
const result = ref<model.OwnerRequestState>();
const earlierResult = ref(false);
let generation = 0;
let active = true;
let draft: model.OwnerRequest | undefined;
let originalBasis: model.WorkingContext | undefined;
const storagePrefix = `omloom-owner-request/${encodeURIComponent(props.actor)}/`;
const storageKey = computed(() => `${storagePrefix}${key(account.value)}/${key(target.value)}`);
type Attempt = { retryKey: string; submissionId: string; intentDigest: string; expiresAt: number; account: AssetRef; target: AssetRef };
const attempt = ref<Attempt>();
const pending = ref<Attempt[]>([]);
const multiplePendingForSelection = computed(() => pending.value.filter(previous => key(previous.account) === key(account.value) && key(previous.target) === key(target.value)).length > 1);
const matchingDrafts = computed(() => preparation.value?.fields.filter(field => proposed[field.key]?.mode !== 'preserve') ?? []);
const unavailableDrafts = computed(() => Object.entries(proposed).filter(([name, edit]) => edit.mode !== 'preserve' && !preparation.value?.fields.some(field => field.key === name)).length);
const pair = () => model.WorkingContext.create(present({ roots: [account.value, target.value].filter((value): value is AssetRef => !!value), expected: preparation.value?.revision }));
const itemName = (item: model.Item) => display(item.fields.find(field => field.name === 'name'));
function caption(item: model.Item) {
  const name = itemName(item);
  const ambiguous = preparation.value?.choices.some(choice => key(choice.target) !== key(item.target) && itemName(choice) === name);
  return name && !ambiguous && !choiceCursor.value && !preparation.value?.next ? name : `${name || 'Resource'} · ${item.target?.assetId}`;
}
const title = (item?: model.Item) => item ? itemName(item) || item.target?.assetId : '';
const propertyLabel = (name: string) => preparation.value?.fields.find(field => field.key === name)?.label ?? props.definitions.find(definition => definition.id === name)?.name ?? (name === 'dns_name' ? 'DNS name' : 'Requested property');
const command = (request: Partial<model.OwnerRequest>, context = pair()) => call({ oneofKind: 'ownerRequest', ownerRequest: model.OwnerRequest.create(request) }, context);

async function intentDigest(intent: Pick<model.OwnerRequest, 'accountRevision' | 'targetRevision' | 'change' | 'arguments' | 'expiresAtMs'>) {
  const arguments_ = [...intent.arguments].sort((a, b) => a.name < b.name ? -1 : a.name > b.name ? 1 : 0);
  const bytes = model.OwnerRequest.toBinary(model.OwnerRequest.create({ ...intent, arguments: arguments_ }));
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', new Uint8Array(bytes)));
  return Array.from(digest, byte => byte.toString(16).padStart(2, '0')).join('');
}

onBeforeUnmount(() => { active = false; generation++; });
onMounted(async () => {
  try {
    const references = new Map<string, Attempt>();
    for (const storage of [localStorage, sessionStorage]) {
      for (let index = 0; index < storage.length; index++) {
        const name = storage.key(index);
        if (!name?.startsWith(storagePrefix)) continue;
        const previous = JSON.parse(storage.getItem(name) ?? 'null') as Attempt | null;
        if (previous && (!props.account || key(previous.account) === key(props.account)) && (!props.target || key(previous.target) === key(props.target))) references.set(previous.retryKey, previous);
      }
    }
    pending.value = [...references.values()];
    if (pending.value.length === 1) { await selectPending(pending.value[0]!); return; }
  } catch (failure) { error.value = requestMessage(failure); return; }
  await prepare();
});

async function selectPending(previous: Attempt) {
  resetSelection();
  account.value = previous.account;
  target.value = previous.target;
  const current = [readAttempt(sessionStorage), readAttempt(localStorage)].find(candidate => candidate?.retryKey === previous.retryKey);
  attempt.value = current ?? previous;
  uncertain.value = true;
  await recover();
}

function readAttempt(storage: Storage) {
  const raw = storage.getItem(storageKey.value);
  if (!raw) return undefined;
  const value = JSON.parse(raw) as Attempt;
  if (typeof value.retryKey !== 'string' || typeof value.submissionId !== 'string' || typeof value.intentDigest !== 'string' || !Number.isSafeInteger(value.expiresAt)) throw Error('The previous request reference is unavailable.');
  return value;
}
function savedAttempt() { return readAttempt(sessionStorage) ?? readAttempt(localStorage); }
async function clearAttempt() {
  const settled = attempt.value;
  if (settled) await navigator.locks.request(storageKey.value, () => {
    // A later submission can share the operation key but still need recovery.
    if (readAttempt(localStorage)?.submissionId === settled.submissionId) localStorage.removeItem(storageKey.value);
    if (readAttempt(sessionStorage)?.submissionId === settled.submissionId) sessionStorage.removeItem(storageKey.value);
  });
  pending.value = pending.value.filter(value => value.retryKey !== settled?.retryKey);
  attempt.value = undefined;
  originalBasis = undefined;
  uncertain.value = false;
  reviewUnconfirmed.value = false;
  attemptMissing.value = false;
}
async function finish(saved: model.OwnerRequestState) {
  if (!saved.operation || key(saved.operation.target) !== key(target.value)) throw Error('The saved request belongs to a different resource.');
  // A reused attempt can resolve to the original accepted payload after a newer
  // review. Compare the complete reviewed intent before claiming it was saved.
  earlierResult.value = draft ? !(saved.argumentsComplete && saved.change === draft.change
    && saved.expiresAtMs === draft.expiresAtMs && saved.accountRevision === draft.accountRevision
    && saved.operation.inventoryRevision === draft.targetRevision && saved.arguments.length === draft.arguments.length
    && draft.arguments.every(field => saved.arguments.some(argument => WireField.equals(field, argument))))
    : !!attempt.value && (!saved.argumentsComplete || attempt.value.intentDigest !== await intentDigest({
      accountRevision: saved.accountRevision, targetRevision: saved.operation.inventoryRevision,
      change: saved.change, arguments: saved.arguments, expiresAtMs: saved.expiresAtMs,
    }));
  result.value = saved;
  try { await clearAttempt(); }
  catch (failure) { error.value = `Could not clear the previous request reference. ${requestMessage(failure)}`; }
  draft = undefined;
  originalBasis = undefined;
  if (!active) return;
  if (earlierResult.value) emit('recovered', saved);
  else emit('saved', saved);
}
async function lookup() {
  if (!attempt.value || !account.value) return;
  attemptMissing.value = false;
  try {
    const reply = await command({ action: model.OwnerRequestAction.LOOKUP, account: account.value, retryKey: attempt.value.retryKey });
    if (!active) return;
    if (reply.oneofKind !== 'ownerRequest' || !reply.ownerRequest.operation) throw Error('Request outcome unavailable.');
    await finish(reply.ownerRequest);
  } catch (failure) {
    if (!active) return;
    attemptMissing.value = failure instanceof Error && 'code' in failure && failure.code === 'NOT_FOUND';
    uncertain.value = true;
    error.value = `${requestMessage(failure)} The previous save is unconfirmed. Check its result again before creating another request for this resource.`;
  }
}
async function prepare(cursor?: string) {
  const turn = ++generation;
  busy.value = true;
  error.value = '';
  try {
    const context = model.WorkingContext.create(present({ ...props.working, expected: undefined }));
    const selection = present({ action: model.OwnerRequestAction.PREPARE, account: account.value, target: target.value });
    const reply = await command(present({ ...selection, preparationCursor: cursor }), context);
    if (!active || turn !== generation) return;
    if (reply.oneofKind !== 'ownerRequestPreparation') throw Error('Request preparation unavailable.');
    const next = reply.ownerRequestPreparation;
    // At most 128 company definitions and the built-in DNS field, 32 per page.
    for (let pages = 1; account.value && target.value && next.next; pages++) {
      if (pages >= 5) throw Error('The property continuation exceeds the supported definition count.');
      const continuation = await command({ ...selection, preparationCursor: next.next }, context);
      if (!active || turn !== generation) return;
      if (continuation.oneofKind !== 'ownerRequestPreparation' || continuation.ownerRequestPreparation.revision !== next.revision) throw Error('The property comparison changed. Prepare it again.');
      next.fields.push(...continuation.ownerRequestPreparation.fields);
      const following = continuation.ownerRequestPreparation.next;
      if (following === undefined) delete next.next;
      else next.next = following;
    }
    preparation.value = next;
    choiceCursor.value = cursor;
    if (!account.value || !target.value) {
      if (!cursor && !next.next && next.choices.length === 1) await choose(next.choices[0]!);
      return;
    }
    const available = new Set(next.fields.map(field => field.key));
    for (const name of Object.keys(proposed)) if (!available.has(name) && proposed[name]?.mode === 'preserve') delete proposed[name];
    for (const field of next.fields) if (!proposed[field.key]) proposed[field.key] = { mode: 'preserve', value: input(field.current) };
    const previous = attempt.value;
    if (!previous && multiplePendingForSelection.value) return;
    attempt.value = reviewUnconfirmed.value && previous ? previous : savedAttempt();
    if (previous?.submissionId !== attempt.value?.submissionId) originalBasis = undefined;
    if (attempt.value && !reviewUnconfirmed.value) await lookup();
  } catch (failure) {
    if (active && turn === generation) {
      preparation.value = undefined;
      error.value = requestMessage(failure);
    }
  } finally { if (turn === generation) busy.value = false; }
}
async function choose(item: model.Item) {
  if (!item.target) return;
  if (!account.value) account.value = item.target;
  else target.value = item.target;
  await prepare();
}
function resetSelection() {
  if (attempt.value) {
    const current = attempt.value;
    const index = pending.value.findIndex(previous => previous.retryKey === current.retryKey);
    if (index < 0) pending.value.push(current);
    else pending.value[index] = current;
  }
  attempt.value = undefined;
  draft = undefined;
  originalBasis = undefined;
  uncertain.value = false;
  reviewUnconfirmed.value = false;
  attemptMissing.value = false;
  deadline.value = '';
  result.value = undefined;
  earlierResult.value = false;
  for (const name of Object.keys(proposed)) delete proposed[name];
  preparation.value = undefined;
  choiceCursor.value = undefined;
}
async function editChoice() {
  resetSelection();
  if (props.account) target.value = undefined;
  else account.value = undefined;
  await prepare();
}
async function send() {
  if (!draft || !originalBasis) return;
  try {
    const reply = await command(draft, originalBasis);
    if (!active) return;
    if (reply.oneofKind !== 'ownerRequest' || !reply.ownerRequest.operation) throw Error('Request outcome unavailable.');
    await finish(reply.ownerRequest);
  } catch (failure) {
    if (!active) return;
    const meta = failure instanceof Error && 'meta' in failure ? failure.meta : undefined;
    if (!uncertain.value && !reviewUnconfirmed.value && meta && typeof meta === 'object' && 'omloom-mutation-outcome' in meta && meta['omloom-mutation-outcome'] === 'not-committed') {
      // The rejected payload still describes the user's intent if another tab
      // accepted a different request under the same key. It is no longer retryable.
      originalBasis = undefined;
      await clearAttempt();
      await prepare();
      if (!attempt.value && !result.value) draft = undefined;
      error.value = `${requestMessage(failure)} Review the current fields before saving again.`;
    } else {
      uncertain.value = true;
      await lookup();
    }
  }
}
async function save() {
  if (busy.value || !preparation.value || !account.value || !target.value || (attempt.value && !reviewUnconfirmed.value) || (!attempt.value && multiplePendingForSelection.value)) return;
  busy.value = true;
  error.value = '';
  try {
    const expiresAt = Date.parse(deadline.value);
    if (!Number.isSafeInteger(expiresAt) || expiresAt <= Date.now()) throw Error('Select when this request should expire.');
    const arguments_: Field[] = matchingDrafts.value.map(field => typedField(field.key, field.type, proposed[field.key]!.value, proposed[field.key]!.mode === 'clear'));
    if (!arguments_.length || arguments_.length > 32) throw Error('Select one to 32 properties.');
    const selectedAccount = account.value, selectedTarget = target.value;
    const reviewed = model.OwnerRequest.create(present({ action: model.OwnerRequestAction.CREATE, account: selectedAccount, target: selectedTarget,
      targetRevision: preparation.value.target?.revision, accountRevision: preparation.value.account?.revision,
      change: 'change-properties', arguments: arguments_, expiresAtMs: BigInt(expiresAt) }));
    const fingerprint = await intentDigest(present({ accountRevision: reviewed.accountRevision, targetRevision: reviewed.targetRevision,
      change: reviewed.change, arguments: reviewed.arguments, expiresAtMs: reviewed.expiresAtMs }));
    const claim = await navigator.locks.request(storageKey.value, () => {
      if (!active) return undefined;
      const shared = readAttempt(localStorage);
      const previous = savedAttempt();
      if (previous && !reviewUnconfirmed.value) return { previous };
      const retryKey = reviewUnconfirmed.value ? attempt.value?.retryKey : previous?.retryKey;
      const reference = { retryKey: retryKey ?? crypto.randomUUID(), submissionId: crypto.randomUUID(), intentDigest: fingerprint, expiresAt, account: selectedAccount, target: selectedTarget };
      // The submitting tab retains its own reference across reload even if
      // another tab observes the outcome and removes the shared reference.
      sessionStorage.setItem(storageKey.value, JSON.stringify(reference));
      if (!shared || shared.retryKey === reference.retryKey) localStorage.setItem(storageKey.value, JSON.stringify(reference));
      return { reference };
    });
    if (!claim || !active) return;
    attempt.value = claim.previous ?? claim.reference;
    draft = { ...reviewed, retryKey: attempt.value.retryKey };
    originalBasis = undefined;
    if (claim.previous) { await lookup(); return; }
    originalBasis = pair();
    await send();
  } catch (failure) { error.value = requestMessage(failure); }
  finally { busy.value = false; }
}
async function recover(retry = false) {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  try {
    if (retry && draft && originalBasis && attempt.value && Date.now() < attempt.value.expiresAt) await send();
    else await lookup();
  } finally { busy.value = false; }
}
async function reviewPrevious() {
  if (!attemptMissing.value || !attempt.value || busy.value) return;
  reviewUnconfirmed.value = true;
  uncertain.value = false;
  await prepare();
}
async function continueEditing() {
  result.value = undefined;
  earlierResult.value = false;
  await prepare();
}
</script>

<template>
<Dialog class="owner-request-editor" title="Request account owner action" :dismissible="!busy" @close="emit('close')">
  <p v-if="error" role="alert">{{ error }}</p>
  <template v-if="result">
    <p v-if="earlierResult" role="status">Earlier request recovered. Your reviewed changes have not been confirmed.</p>
    <p v-else role="status">Request saved. {{ result.ownerReported ? 'Needs independent verification.' : result.approved ? 'Waiting for the account owner.' : 'Waiting for independent approval.' }}</p>
    <dl><template v-for="argument in result.arguments" :key="argument.name"><dt>{{ propertyLabel(argument.name) }}</dt><dd>{{ display(argument) }}</dd></template></dl>
    <p v-if="!result.argumentsComplete" class="hint">Some requested properties are outside your current read permissions.</p>
    <p>Valid until {{ new Date(Number(result.expiresAtMs)).toLocaleString() }}</p>
    <button v-if="earlierResult" class="primary" :disabled="busy" @click="continueEditing">Continue editing</button>
    <button class="primary" :disabled="busy" @click="emit('close')">Return to resource</button>
  </template>
  <template v-else-if="uncertain">
    <p role="status">Checking the previous owner request.</p>
    <button :disabled="busy" @click="recover()">Check saved request</button>
    <button v-if="draft && originalBasis && attempt && Date.now() < attempt.expiresAt" :disabled="busy" @click="recover(true)">Retry same request</button>
    <button v-if="attemptMissing" type="button" :disabled="busy" @click="reviewPrevious">Review current values for this request</button>
    <button v-if="!(props.account && props.target)" type="button" :disabled="busy" @click="editChoice">Choose another {{ props.account ? 'resource' : 'account' }}</button>
    <button type="button" :disabled="busy" @click="emit('close')">Return to resource</button>
  </template>
  <template v-else-if="preparation">
    <dl><template v-if="preparation.account"><dt>Account</dt><dd>{{ title(preparation.account) }}</dd></template><template v-if="preparation.target"><dt>Managed resource</dt><dd>{{ title(preparation.target) }}</dd></template></dl>
    <template v-if="!account || !target">
      <h3>{{ account ? 'Choose managed resource' : 'Choose account' }}</h3>
      <p v-if="!preparation.choices.length">No eligible binding is available.</p>
      <ul><li v-for="item in preparation.choices" :key="key(item.target)"><button :disabled="busy" @click="choose(item)">{{ caption(item) }}</button></li></ul>
      <button v-if="choiceCursor" :disabled="busy" @click="prepare()">First choices</button>
      <button v-if="preparation.next" :disabled="busy" @click="prepare(preparation.next)">Next choices</button>
    </template>
    <form v-else @submit.prevent="save">
      <p class="hint">Recorded values are inventory facts. The owner must make and independently verify the external change.</p>
      <p v-if="unavailableDrafts" class="hint">{{ unavailableDrafts }} requested {{ unavailableDrafts === 1 ? 'change is' : 'changes are' }} currently unavailable.</p>
      <p v-if="reviewUnconfirmed" role="status">The earlier request was not found. Review the current values to retry the same request reference.</p>
      <button v-if="!(props.account && props.target)" type="button" :disabled="busy" @click="editChoice">Change {{ props.account ? 'resource' : 'account' }}</button>
      <p v-if="!preparation.fields.length">No permitted requestable properties are available.</p>
      <fieldset :disabled="busy">
        <legend>Requested properties</legend>
        <div v-for="field in preparation.fields" :key="field.key" class="owner-request-field">
          <h4>{{ field.label }}</h4>
          <p>Recorded in Omloom: {{ field.current ? display(field.current) : 'Unknown' }}</p>
          <label>{{ field.label }} change<select v-model="proposed[field.key]!.mode"><option value="preserve">Do not request</option><option value="set">Set requested value</option><option value="clear">Clear explicitly</option></select></label>
          <template v-if="proposed[field.key]!.mode === 'set'">
            <label>{{ field.label }} requested value
              <select v-if="field.type === model.FieldType.BOOLEAN" v-model="proposed[field.key]!.value" required><option disabled value="">Choose true or false</option><option value="true">True</option><option value="false">False</option></select>
              <select v-else-if="field.type === model.FieldType.CHOICE" v-model="proposed[field.key]!.value" required><option disabled value="">Choose value</option><option v-for="choice in field.choices" :key="choice" :value="choice">{{ choice }}</option></select>
              <input v-else v-model="proposed[field.key]!.value" :type="field.type === model.FieldType.DATE ? 'date' : 'text'" :inputmode="field.type === model.FieldType.INTEGER ? 'numeric' : undefined" maxlength="2048" />
            </label>
          </template>
        </div>
        <label>Valid until<input v-model="deadline" required type="datetime-local" /></label>
      </fieldset>
      <button type="submit" class="primary" :disabled="busy || (!attempt && multiplePendingForSelection) || !matchingDrafts.length || matchingDrafts.length > 32">Save request</button>
    </form>
  </template>
  <p v-else-if="busy" role="status">Loading permitted request inputs…</p>
  <template v-else><button @click="prepare()">Retry preparation</button><button v-if="account&&target&&!(props.account&&props.target)" @click="editChoice">Change {{ props.account ? 'resource' : 'account' }}</button></template>
  <template v-if="!result && !uncertain && pending.length">
    <h3>Unconfirmed requests</h3>
    <button v-for="previous in pending" :key="previous.retryKey" :disabled="busy" @click="selectPending(previous)">Check unconfirmed request</button>
  </template>
</Dialog>
</template>
