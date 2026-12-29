<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, reactive, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import TypedValue from './TypedValue.vue';
import { Field as WireField } from '../generated/omloom/v1/contracts';
import {
  call,
  display,
  input,
  key,
  model,
  requestMessage,
  typedField,
  type AssetRef,
  type Field,
} from './api';
import { useFieldErrors } from '@/composables/use-field-errors';
import { useRules } from '@/composables/use-rules';
import { provenNotCommitted } from '@/services/mutation-outcome';
import { present } from '@/services/present';

const props = defineProps<{
  account?: AssetRef | undefined;
  target?: AssetRef | undefined;
  working: model.WorkingContext;
  actor: string;
  definitions: model.Definition[];
}>();
const emit = defineEmits<{
  close: [];
  saved: [result: model.OwnerRequestState];
  recovered: [result: model.OwnerRequestState];
}>();
const { t } = useI18n();
const { future } = useRules();

/** The server accepts no more properties in one request. */
const MAX_CHANGES = 32;
/** At most 128 company definitions and the built-in DNS field, 32 per page. */
const MAX_PAGES = 5;
const MODES = ['preserve', 'set', 'clear'] as const;

const control = { outlined: true, dense: true };
const primary = { unelevated: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const modes = MODES.map((value) => ({ value, label: t(`ownerRequest.modes.${value}`) }));

const account = ref(props.account),
  target = ref(props.target);
const preparation = ref<model.OwnerRequestPreparation>();
const choiceCursor = ref<string>();
const proposed = reactive<Record<string, { mode: (typeof MODES)[number]; value: string }>>({});
const deadline = ref('');
const error = ref(''),
  busy = ref(false),
  uncertain = ref(false);
const reviewUnconfirmed = ref(false),
  attemptMissing = ref(false);
const result = ref<model.OwnerRequestState>();
const earlierResult = ref(false);
let generation = 0;
let active = true;
let draft: model.OwnerRequest | undefined;
let originalBasis: model.WorkingContext | undefined;
const storagePrefix = `omloom-owner-request/${encodeURIComponent(props.actor)}/`;
const storageKey = computed(() => `${storagePrefix}${key(account.value)}/${key(target.value)}`);
type Attempt = {
  retryKey: string;
  submissionId: string;
  intentDigest: string;
  expiresAt: number;
  account: AssetRef;
  target: AssetRef;
};
const attempt = ref<Attempt>();
const pending = ref<Attempt[]>([]);
const multiplePendingForSelection = computed(
  () =>
    pending.value.filter(
      (previous) =>
        key(previous.account) === key(account.value) && key(previous.target) === key(target.value),
    ).length > 1,
);
const matchingDrafts = computed(
  () => preparation.value?.fields.filter((field) => proposed[field.key]?.mode !== 'preserve') ?? [],
);
const unavailableDrafts = computed(
  () =>
    Object.entries(proposed).filter(
      ([name, edit]) =>
        edit.mode !== 'preserve' && !preparation.value?.fields.some((field) => field.key === name),
    ).length,
);
const { fieldErrors, refuse, clear } = useFieldErrors(() =>
  matchingDrafts.value
    .filter((field) => proposed[field.key]?.mode === 'set')
    .map((field) => field.key),
);

/** The page that opened the form chose both sides; otherwise the missing one can be changed here. */
const selectable = computed(() => !(props.account && props.target));
const pair = () =>
  model.WorkingContext.create(
    present({
      roots: [account.value, target.value].filter((value): value is AssetRef => !!value),
      expected: preparation.value?.revision,
    }),
  );
const itemName = (item: model.Item) => display(item.fields.find((field) => field.name === 'name'));
function caption(item: model.Item) {
  const name = itemName(item);
  const ambiguous = preparation.value?.choices.some(
    (choice) => key(choice.target) !== key(item.target) && itemName(choice) === name,
  );
  return name && !ambiguous && !choiceCursor.value && !preparation.value?.next
    ? name
    : t('ownerRequest.choice', {
        name: name || t('ownerRequest.unnamed'),
        id: item.target?.assetId,
      });
}
const title = (item: model.Item) => itemName(item) || item.target?.assetId;
const propertyLabel = (name: string) =>
  preparation.value?.fields.find((field) => field.key === name)?.label ??
  props.definitions.find((definition) => definition.id === name)?.name ??
  t(name === 'dns_name' ? 'ownerRequest.dnsName' : 'ownerRequest.property');
const outcome = computed(() => {
  if (earlierResult.value) return t('ownerRequest.saved.earlier');
  if (result.value?.ownerReported) return t('ownerRequest.saved.reported');
  return t(result.value?.approved ? 'ownerRequest.saved.approved' : 'ownerRequest.saved.waiting');
});
const command = (request: Partial<model.OwnerRequest>, context = pair()) =>
  call({ oneofKind: 'ownerRequest', ownerRequest: model.OwnerRequest.create(request) }, context);

async function intentDigest(
  intent: Pick<
    model.OwnerRequest,
    'accountRevision' | 'targetRevision' | 'change' | 'arguments' | 'expiresAtMs'
  >,
) {
  const arguments_ = [...intent.arguments].sort((a, b) =>
    a.name < b.name ? -1 : a.name > b.name ? 1 : 0,
  );
  const bytes = model.OwnerRequest.toBinary(
    model.OwnerRequest.create({ ...intent, arguments: arguments_ }),
  );
  const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', new Uint8Array(bytes)));
  return Array.from(digest, (byte) => byte.toString(16).padStart(2, '0')).join('');
}

onBeforeUnmount(() => {
  active = false;
  generation++;
});
onMounted(async () => {
  try {
    const references = new Map<string, Attempt>();
    for (const storage of [localStorage, sessionStorage]) {
      for (let index = 0; index < storage.length; index++) {
        const name = storage.key(index);
        if (!name?.startsWith(storagePrefix)) continue;
        const previous = JSON.parse(storage.getItem(name) ?? 'null') as Attempt | null;
        if (
          previous &&
          (!props.account || key(previous.account) === key(props.account)) &&
          (!props.target || key(previous.target) === key(props.target))
        )
          references.set(previous.retryKey, previous);
      }
    }
    pending.value = [...references.values()];
    if (pending.value.length === 1) {
      await selectPending(pending.value[0]!);
      return;
    }
  } catch (failure) {
    error.value = requestMessage(failure);
    return;
  }
  await prepare();
});

async function selectPending(previous: Attempt) {
  resetSelection();
  account.value = previous.account;
  target.value = previous.target;
  const current = [readAttempt(sessionStorage), readAttempt(localStorage)].find(
    (candidate) => candidate?.retryKey === previous.retryKey,
  );
  attempt.value = current ?? previous;
  uncertain.value = true;
  await recover();
}

function readAttempt(storage: Storage) {
  const raw = storage.getItem(storageKey.value);
  if (!raw) return undefined;
  const value = JSON.parse(raw) as Attempt;
  if (
    typeof value.retryKey !== 'string' ||
    typeof value.submissionId !== 'string' ||
    typeof value.intentDigest !== 'string' ||
    !Number.isSafeInteger(value.expiresAt)
  )
    throw Error(t('ownerRequest.errors.reference'));
  return value;
}
function savedAttempt() {
  return readAttempt(sessionStorage) ?? readAttempt(localStorage);
}
async function clearAttempt() {
  const settled = attempt.value;
  if (settled)
    await navigator.locks.request(storageKey.value, () => {
      // A later submission can share the operation key but still need recovery.
      if (readAttempt(localStorage)?.submissionId === settled.submissionId)
        localStorage.removeItem(storageKey.value);
      if (readAttempt(sessionStorage)?.submissionId === settled.submissionId)
        sessionStorage.removeItem(storageKey.value);
    });
  pending.value = pending.value.filter((value) => value.retryKey !== settled?.retryKey);
  attempt.value = undefined;
  originalBasis = undefined;
  uncertain.value = false;
  reviewUnconfirmed.value = false;
  attemptMissing.value = false;
}
async function finish(saved: model.OwnerRequestState) {
  if (!saved.operation || key(saved.operation.target) !== key(target.value))
    throw Error(t('ownerRequest.errors.otherResource'));
  // A reused attempt can resolve to the original accepted payload after a newer
  // review. Compare the complete reviewed intent before claiming it was saved.
  earlierResult.value = draft
    ? !(
        saved.argumentsComplete &&
        saved.change === draft.change &&
        saved.expiresAtMs === draft.expiresAtMs &&
        saved.accountRevision === draft.accountRevision &&
        saved.operation.inventoryRevision === draft.targetRevision &&
        saved.arguments.length === draft.arguments.length &&
        draft.arguments.every((field) =>
          saved.arguments.some((argument) => WireField.equals(field, argument)),
        )
      )
    : !!attempt.value &&
      (!saved.argumentsComplete ||
        attempt.value.intentDigest !==
          (await intentDigest({
            accountRevision: saved.accountRevision,
            targetRevision: saved.operation.inventoryRevision,
            change: saved.change,
            arguments: saved.arguments,
            expiresAtMs: saved.expiresAtMs,
          })));
  result.value = saved;
  try {
    await clearAttempt();
  } catch (failure) {
    error.value = t('ownerRequest.errors.notCleared', { reason: requestMessage(failure) });
  }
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
    const reply = await command({
      action: model.OwnerRequestAction.LOOKUP,
      account: account.value,
      retryKey: attempt.value.retryKey,
    });
    if (!active) return;
    if (reply.oneofKind !== 'ownerRequest' || !reply.ownerRequest.operation)
      throw Error(t('ownerRequest.errors.outcome'));
    await finish(reply.ownerRequest);
  } catch (failure) {
    if (!active) return;
    attemptMissing.value =
      failure instanceof Error && 'code' in failure && failure.code === 'NOT_FOUND';
    uncertain.value = true;
    error.value = t('ownerRequest.errors.unconfirmed', { reason: requestMessage(failure) });
  }
}
async function prepare(cursor?: string) {
  const turn = ++generation;
  busy.value = true;
  error.value = '';
  try {
    const context = model.WorkingContext.create(present({ ...props.working, expected: undefined }));
    const selection = present({
      action: model.OwnerRequestAction.PREPARE,
      account: account.value,
      target: target.value,
    });
    const reply = await command(present({ ...selection, preparationCursor: cursor }), context);
    if (!active || turn !== generation) return;
    if (reply.oneofKind !== 'ownerRequestPreparation')
      throw Error(t('ownerRequest.errors.preparation'));
    const next = reply.ownerRequestPreparation;
    for (let pages = 1; account.value && target.value && next.next; pages++) {
      if (pages >= MAX_PAGES) throw Error(t('ownerRequest.errors.tooManyProperties'));
      const continuation = await command({ ...selection, preparationCursor: next.next }, context);
      if (!active || turn !== generation) return;
      if (
        continuation.oneofKind !== 'ownerRequestPreparation' ||
        continuation.ownerRequestPreparation.revision !== next.revision
      )
        throw Error(t('ownerRequest.errors.comparisonChanged'));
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
    const available = new Set(next.fields.map((field) => field.key));
    for (const name of Object.keys(proposed))
      if (!available.has(name) && proposed[name]?.mode === 'preserve') delete proposed[name];
    for (const field of next.fields)
      if (!proposed[field.key])
        proposed[field.key] = { mode: 'preserve', value: input(field.current) };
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
  } finally {
    if (turn === generation) busy.value = false;
  }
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
    const index = pending.value.findIndex((previous) => previous.retryKey === current.retryKey);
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
  fieldErrors.value = {};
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
    if (reply.oneofKind !== 'ownerRequest' || !reply.ownerRequest.operation)
      throw Error(t('ownerRequest.errors.outcome'));
    await finish(reply.ownerRequest);
  } catch (failure) {
    if (!active) return;
    if (!uncertain.value && !reviewUnconfirmed.value && provenNotCommitted(failure)) {
      // The rejected payload still describes the user's intent if another tab
      // accepted a different request under the same key. It is no longer retryable.
      originalBasis = undefined;
      await clearAttempt();
      await prepare();
      if (!attempt.value && !result.value) draft = undefined;
      error.value = t('ownerRequest.errors.review', { reason: refuse(failure) });
    } else {
      uncertain.value = true;
      await lookup();
    }
  }
}
async function save() {
  if (
    busy.value ||
    !preparation.value ||
    !account.value ||
    !target.value ||
    (attempt.value && !reviewUnconfirmed.value) ||
    (!attempt.value && multiplePendingForSelection.value)
  )
    return;
  busy.value = true;
  error.value = '';
  fieldErrors.value = {};
  try {
    const expiresAt = Date.parse(deadline.value);
    const arguments_: Field[] = matchingDrafts.value.map((field) =>
      typedField(
        field.key,
        field.type,
        proposed[field.key]!.value,
        proposed[field.key]!.mode === 'clear',
      ),
    );
    const selectedAccount = account.value,
      selectedTarget = target.value;
    const reviewed = model.OwnerRequest.create(
      present({
        action: model.OwnerRequestAction.CREATE,
        account: selectedAccount,
        target: selectedTarget,
        targetRevision: preparation.value.target?.revision,
        accountRevision: preparation.value.account?.revision,
        change: 'change-properties',
        arguments: arguments_,
        expiresAtMs: BigInt(expiresAt),
      }),
    );
    const fingerprint = await intentDigest(
      present({
        accountRevision: reviewed.accountRevision,
        targetRevision: reviewed.targetRevision,
        change: reviewed.change,
        arguments: reviewed.arguments,
        expiresAtMs: reviewed.expiresAtMs,
      }),
    );
    const claim = await navigator.locks.request(storageKey.value, () => {
      if (!active) return undefined;
      const shared = readAttempt(localStorage);
      const previous = savedAttempt();
      if (previous && !reviewUnconfirmed.value) return { previous };
      const retryKey = reviewUnconfirmed.value ? attempt.value?.retryKey : previous?.retryKey;
      const reference = {
        retryKey: retryKey ?? crypto.randomUUID(),
        submissionId: crypto.randomUUID(),
        intentDigest: fingerprint,
        expiresAt,
        account: selectedAccount,
        target: selectedTarget,
      };
      // The submitting tab retains its own reference across reload even if
      // another tab observes the outcome and removes the shared reference.
      sessionStorage.setItem(storageKey.value, JSON.stringify(reference));
      if (!shared || shared.retryKey === reference.retryKey)
        localStorage.setItem(storageKey.value, JSON.stringify(reference));
      return { reference };
    });
    if (!claim || !active) return;
    attempt.value = claim.previous ?? claim.reference;
    draft = { ...reviewed, retryKey: attempt.value.retryKey };
    originalBasis = undefined;
    if (claim.previous) {
      await lookup();
      return;
    }
    originalBasis = pair();
    await send();
  } catch (failure) {
    error.value = requestMessage(failure);
  } finally {
    busy.value = false;
  }
}
async function recover(retry = false) {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  try {
    if (retry && draft && originalBasis && attempt.value && Date.now() < attempt.value.expiresAt)
      await send();
    else await lookup();
  } finally {
    busy.value = false;
  }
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
  <Dialog
    :title="$t('ownerRequest.title')"
    :dismissible="!busy"
    :holds-input="!result"
    @close="emit('close')"
  >
    <q-card-section v-if="error">
      <q-banner role="alert" rounded class="bg-negative text-white">{{ error }}</q-banner>
    </q-card-section>
    <template v-if="result">
      <q-card-section class="q-gutter-y-md text-break">
        <p role="status">{{ outcome }}</p>
        <q-list separator>
          <q-item v-for="argument in result.arguments" :key="argument.name" class="q-px-none">
            <q-item-section>
              <q-item-label caption>{{ propertyLabel(argument.name) }}</q-item-label>
              <q-item-label>{{ display(argument) }}</q-item-label>
            </q-item-section>
          </q-item>
        </q-list>
        <p v-if="!result.argumentsComplete" class="text-grey-8">
          {{ $t('ownerRequest.saved.incomplete') }}
        </p>
        <p>
          {{
            $t('ownerRequest.saved.validUntil', {
              time: new Date(Number(result.expiresAtMs)).toLocaleString(),
            })
          }}
        </p>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-bind="earlierResult ? secondary : primary"
          :disable="busy"
          :label="$t('ownerRequest.return')"
          @click="emit('close')"
        />
        <q-btn
          v-if="earlierResult"
          v-bind="primary"
          :disable="busy"
          :label="$t('ownerRequest.saved.continue')"
          @click="continueEditing"
        />
      </q-card-actions>
    </template>
    <template v-else-if="uncertain">
      <q-card-section>
        <p role="status" class="q-mb-none">{{ $t('ownerRequest.uncertain.checking') }}</p>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-bind="secondary"
          :disable="busy"
          :label="$t('ownerRequest.return')"
          @click="emit('close')"
        />
        <q-btn
          v-if="selectable"
          v-bind="secondary"
          :disable="busy"
          :label="
            $t(
              props.account
                ? 'ownerRequest.chooseAnotherResource'
                : 'ownerRequest.chooseAnotherAccount',
            )
          "
          @click="editChoice"
        />
        <q-btn
          v-if="attemptMissing"
          v-bind="secondary"
          :disable="busy"
          :label="$t('ownerRequest.uncertain.review')"
          @click="reviewPrevious"
        />
        <q-btn
          v-if="draft && originalBasis && attempt && Date.now() < attempt.expiresAt"
          v-bind="secondary"
          :disable="busy"
          :label="$t('ownerRequest.uncertain.retry')"
          @click="recover(true)"
        />
        <q-btn
          v-bind="primary"
          :disable="busy"
          :label="$t('ownerRequest.uncertain.check')"
          @click="recover()"
        />
      </q-card-actions>
    </template>
    <template v-else-if="preparation">
      <q-card-section v-if="preparation.account || preparation.target" class="text-break">
        <div v-if="preparation.account">
          {{ $t('ownerRequest.account', { name: title(preparation.account) }) }}
        </div>
        <div v-if="preparation.target">
          {{ $t('ownerRequest.target', { name: title(preparation.target) }) }}
        </div>
      </q-card-section>
      <q-card-section v-if="!account || !target" class="q-gutter-y-md">
        <h3 class="q-mb-none">
          {{ $t(account ? 'ownerRequest.chooseResource' : 'ownerRequest.chooseAccount') }}
        </h3>
        <p v-if="!preparation.choices.length" class="text-grey-8">
          {{ $t('ownerRequest.noChoices') }}
        </p>
        <q-list v-else separator>
          <q-item
            v-for="(item, i) in preparation.choices"
            :key="key(item.target) || i"
            class="q-px-none"
          >
            <q-item-section>
              <q-btn
                flat
                rounded
                no-caps
                align="left"
                color="primary"
                class="text-break"
                :disable="busy"
                :label="caption(item)"
                @click="choose(item)"
              />
            </q-item-section>
          </q-item>
        </q-list>
        <div v-if="choiceCursor || preparation.next" class="row q-gutter-sm">
          <q-btn
            v-if="choiceCursor"
            v-bind="secondary"
            :disable="busy"
            :label="$t('ownerRequest.firstChoices')"
            @click="prepare()"
          />
          <q-btn
            v-if="preparation.next"
            v-bind="secondary"
            :disable="busy"
            :label="$t('ownerRequest.nextChoices')"
            @click="prepare(preparation.next)"
          />
        </div>
      </q-card-section>
      <q-form v-else @submit="save">
        <q-card-section class="q-gutter-y-md">
          <p class="text-grey-8">{{ $t('ownerRequest.hint') }}</p>
          <p v-if="unavailableDrafts" class="text-grey-8">
            {{
              $t('ownerRequest.unavailableDrafts', { count: unavailableDrafts }, unavailableDrafts)
            }}
          </p>
          <p v-if="reviewUnconfirmed" role="status">{{ $t('ownerRequest.notFound') }}</p>
          <q-btn
            v-if="selectable"
            v-bind="secondary"
            :disable="busy"
            :label="
              $t(props.account ? 'ownerRequest.changeResource' : 'ownerRequest.changeAccount')
            "
            @click="editChoice"
          />
          <h3 class="q-mb-none">{{ $t('ownerRequest.properties') }}</h3>
          <p v-if="!preparation.fields.length" class="text-grey-8">
            {{ $t('ownerRequest.noProperties') }}
          </p>
          <div v-for="field in preparation.fields" :key="field.key" class="q-gutter-y-sm">
            <h4 class="q-mb-none text-break">{{ field.label }}</h4>
            <p class="text-grey-8 text-break">
              {{
                $t('ownerRequest.recorded', {
                  value: field.current ? display(field.current) : $t('ownerRequest.unknown'),
                })
              }}
            </p>
            <q-select
              v-model="proposed[field.key]!.mode"
              v-bind="control"
              emit-value
              map-options
              :disable="busy"
              :options="modes"
              :label="$t('ownerRequest.change', { property: field.label })"
            />
            <TypedValue
              v-if="proposed[field.key]!.mode === 'set'"
              v-model="proposed[field.key]!.value"
              :disable="busy"
              :field="{ id: field.key, type: field.type, choices: field.choices }"
              :label="$t('ownerRequest.value', { property: field.label })"
              :refused="fieldErrors[field.key]"
              @update:model-value="clear(field.key)"
            />
          </div>
          <q-input
            v-model="deadline"
            v-bind="control"
            type="datetime-local"
            stack-label
            :disable="busy"
            :label="$t('ownerRequest.deadline')"
            :rules="future"
            lazy-rules
          />
        </q-card-section>
        <q-card-actions align="right">
          <q-btn
            type="submit"
            v-bind="primary"
            :disable="
              busy ||
              (!attempt && multiplePendingForSelection) ||
              !matchingDrafts.length ||
              matchingDrafts.length > MAX_CHANGES
            "
            :label="$t('ownerRequest.save')"
          />
        </q-card-actions>
      </q-form>
    </template>
    <q-card-section v-else-if="busy" class="q-gutter-y-md">
      <q-skeleton v-for="row in 4" :key="row" type="QInput" />
    </q-card-section>
    <q-card-actions v-else align="right">
      <q-btn
        v-if="account && target && selectable"
        v-bind="secondary"
        :label="$t(props.account ? 'ownerRequest.changeResource' : 'ownerRequest.changeAccount')"
        @click="editChoice"
      />
      <q-btn v-bind="primary" :label="$t('ownerRequest.retryPreparation')" @click="prepare()" />
    </q-card-actions>
    <q-card-section v-if="!result && !uncertain && pending.length">
      <h3>{{ $t('ownerRequest.pending.title') }}</h3>
      <div class="row q-gutter-sm">
        <q-btn
          v-for="previous in pending"
          :key="previous.retryKey"
          v-bind="secondary"
          :disable="busy"
          :label="$t('ownerRequest.pending.check')"
          @click="selectPending(previous)"
        />
      </div>
    </q-card-section>
  </Dialog>
</template>
