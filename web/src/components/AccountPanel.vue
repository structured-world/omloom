<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import AccountBindingEditor from './AccountBindingEditor.vue';
import AccountMetadataEditor from './AccountMetadataEditor.vue';
import ManualOwnerRequest from './ManualOwnerRequest.vue';
import OwnerRequestEditor from './OwnerRequestEditor.vue';
import OwnerRequestReview from './OwnerRequestReview.vue';
import { call, model, EffectOutcome, OperationState, display, key, type AssetRef } from './api';
import { useCurrentRead } from '@/composables/use-current-read';
import { useExclusive } from '@/composables/use-exclusive';
import { present } from '@/services/present';

const props = defineProps<{
  item: model.Item;
  working: model.WorkingContext;
  actor: string;
  definitions: model.Definition[];
}>();
const emit = defineEmits<{ changed: []; open: [target: AssetRef]; share: [] }>();
const { t } = useI18n();
const { busy, error, exclusively, quietly } = useExclusive();

const action = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const {
  AccountCapability: Capability,
  AccountDelegation,
  AccountLinkKind,
  OwnerRequestAction,
} = model;
const CAPABILITIES = [
  Capability.SHARE_REFERENCE,
  Capability.WORKLOAD_USE,
  Capability.REVEAL_SECRET,
  Capability.ROTATE,
  Capability.DELEGATE,
  Capability.REQUEST_CHANGE,
  Capability.APPROVE_CHANGE,
  Capability.EXECUTE_CHANGE,
];
const METADATA_FIELDS = [
  'issuer',
  'subject',
  'account_kind',
  'delegation',
  'login',
  'sender',
  'credential_binding_id',
  'recovery_route',
];
const BINDINGS = 'account.bindings';

const state = ref<model.ExternalAccountState>();
const editor = ref<'' | 'metadata' | 'binding' | 'request' | 'properties'>('');
const removal = ref<{ link: model.AccountLink; name: string }>();
const capabilitiesShown = ref(false);
const selectedRequest = ref<model.OwnerRequestState>();
const refreshRequired = ref(false);
let ownerRequestChanged = false;

const can = (capability: model.AccountCapability) =>
  state.value?.authorized.includes(capability) ?? false;
const metadata = computed(() => state.value?.metadata);
const ownerOnly = computed(() => metadata.value?.delegation === AccountDelegation.OWNER_ONLY);
const delegationNote = computed(() =>
  t(
    `account.delegationNotes.${AccountDelegation[metadata.value?.delegation ?? AccountDelegation.UNSPECIFIED]}`,
  ),
);
// This form replaces metadata, so every omitted value must be known absent rather than hidden.
const metadataEditable = computed(
  () =>
    state.value?.metadataFullyReadable &&
    METADATA_FIELDS.every((field) => state.value?.writable.includes(field)),
);
const metadataRestricted = computed(
  () =>
    !metadataEditable.value &&
    METADATA_FIELDS.some((field) => state.value?.writable.includes(field)),
);
const bindingsEditable = computed(() => state.value?.writable.includes(BINDINGS));
const managed = computed(
  () => state.value?.links.filter((link) => link.kind === AccountLinkKind.MANAGED_RESOURCE) ?? [],
);
const requestable = computed(() =>
  managed.value.flatMap((link) => {
    const item = related(link.target);
    return item?.target ? [{ item, name: name(item.target) }] : [];
  }),
);
const context = computed(() =>
  model.WorkingContext.create(present({ ...props.working, expected: state.value?.revision })),
);
/** Requests are made against the revision that this panel has read, not the one the page shows. */
const account = computed(() => state.value?.item ?? props.item);

function related(target: AssetRef | undefined) {
  return state.value?.related.find((item) => key(item.target) === key(target));
}
function name(target: AssetRef | undefined) {
  return (
    display(related(target)?.fields.find((field) => field.name === 'name')) || target?.assetId || ''
  );
}
function requestState(value: OperationState) {
  const known = value === OperationState.BLOCKED || value === OperationState.NEEDS_ATTENTION;
  return t(`account.requests.states.${known ? OperationState[value] : 'other'}`);
}

async function sendAccount(request: Partial<model.ExternalAccount>, working = context.value) {
  const result = await call(
    {
      oneofKind: 'externalAccount',
      externalAccount: model.ExternalAccount.create(
        present({ ...request, target: props.item.target }),
      ),
    },
    working,
  );
  if (result.oneofKind !== 'externalAccount') throw Error(t('account.unavailable'));
  return result.externalAccount;
}
async function sendRequest(request: Partial<model.OwnerRequest>) {
  const result = await call(
    {
      oneofKind: 'ownerRequest',
      ownerRequest: model.OwnerRequest.create(present({ ...request, account: props.item.target })),
    },
    context.value,
  );
  if (result.oneofKind !== 'ownerRequest') throw Error(t('account.unavailable'));
  return result.ownerRequest;
}
function readRequest(operationId: string) {
  return sendRequest({ action: OwnerRequestAction.READ, operationId });
}
async function load(requestsCursor?: string) {
  state.value = await sendAccount(present({ requestsCursor }));
  if (refreshRequired.value && selectedRequest.value?.operation) {
    selectedRequest.value = await readRequest(selectedRequest.value.operation.operationId);
  }
  refreshRequired.value = false;
}
function refreshAccount(requestsCursor?: string) {
  return exclusively(() => load(requestsCursor));
}
onMounted(() => refreshAccount());
defineExpose({ refresh: () => refreshAccount() });
// A cursor belongs to one revision, so newer requests start from their first page.
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => state.value?.revision,
  busy: () => busy.value,
  read: () =>
    refreshRequired.value
      ? refreshAccount()
      : quietly(
          () => sendAccount({}),
          (next) => {
            state.value = next;
          },
        ),
});

/** Its caller shows a failure next to the input that caused it. */
async function change(request: Partial<model.ExternalAccount>, working?: model.WorkingContext) {
  state.value = await sendAccount(
    present({ ...request, expected: state.value?.item?.revision }),
    working,
  );
  closeBinding();
  emit('changed');
}
function changeBinding(link: model.AccountLink) {
  const roots = [props.item.target, link.target].filter((target) => !!target);
  const working = model.WorkingContext.create(present({ roots, expected: state.value?.revision }));
  return change(removal.value ? { remove: [link] } : { add: [link] }, working);
}
function closeBinding() {
  editor.value = '';
  removal.value = undefined;
}

function requestChanged() {
  ownerRequestChanged = true;
  refreshRequired.value = true;
}
function requestSaved(request: model.OwnerRequestState) {
  editor.value = '';
  selectedRequest.value = request;
  requestChanged();
  void refreshAccount();
}
function refreshAfterRequest() {
  if (!ownerRequestChanged) return;
  ownerRequestChanged = false;
  emit('changed');
}
function closeProperties() {
  editor.value = '';
  refreshAfterRequest();
}
function closeRequest() {
  selectedRequest.value = undefined;
  refreshAfterRequest();
}
function openRequest(operationId: string) {
  return exclusively(async () => {
    selectedRequest.value = await readRequest(operationId);
  });
}
function transition(next: model.OwnerRequestAction, reportedOutcome = EffectOutcome.UNSPECIFIED) {
  const operation = selectedRequest.value?.operation;
  if (!operation || refreshRequired.value) return;
  return exclusively(async () => {
    selectedRequest.value = await sendRequest(
      present({
        action: next,
        accountRevision: state.value?.item?.revision,
        operationId: operation.operationId,
        expected: operation.revision,
        reportedOutcome,
      }),
    );
    requestChanged();
    await load();
  });
}
</script>

<template>
  <section :aria-label="$t('account.title')">
    <h3>{{ $t('account.title') }}</h3>
    <q-banner
      v-if="error && !selectedRequest"
      role="alert"
      rounded
      class="bg-negative text-white q-mb-md"
      >{{ error }}</q-banner
    >
    <template v-if="state">
      <dl v-if="metadata">
        <template v-if="metadata.issuer"
          ><dt>{{ $t('account.facts.issuer') }}</dt>
          <dd>{{ metadata.issuer }}</dd></template
        >
        <template v-if="metadata.subject"
          ><dt>{{ $t('account.facts.subject') }}</dt>
          <dd>{{ metadata.subject }}</dd></template
        >
        <dt>{{ $t('account.facts.kind') }}</dt>
        <dd>{{ $t(`account.kinds.${model.ExternalAccountKind[metadata.kind]}`) }}</dd>
        <template v-if="metadata.login"
          ><dt>{{ $t('account.facts.login') }}</dt>
          <dd>{{ metadata.login }}</dd></template
        >
        <template v-if="metadata.sender"
          ><dt>{{ $t('account.facts.sender') }}</dt>
          <dd>{{ metadata.sender }}</dd></template
        >
      </dl>
      <q-banner v-if="ownerOnly" rounded class="bg-warning text-dark q-mb-md">{{
        delegationNote
      }}</q-banner>
      <p v-else class="text-grey-8">{{ delegationNote }}</p>
      <p v-if="metadata?.recoveryRoute" class="text-break">
        {{ $t('account.recovery', { route: metadata.recoveryRoute }) }}
      </p>
      <p v-if="metadataRestricted" class="text-grey-8">{{ $t('account.metadataRestricted') }}</p>
      <div class="row q-gutter-sm">
        <q-btn
          v-if="metadataEditable"
          v-bind="action"
          :label="$t('account.metadata.edit')"
          @click="editor = 'metadata'"
        />
        <q-btn
          v-if="bindingsEditable"
          v-bind="action"
          :label="$t('account.bindings.add')"
          @click="editor = 'binding'"
        />
        <q-btn
          v-if="can(Capability.SHARE_REFERENCE)"
          v-bind="action"
          :label="$t('account.share')"
          @click="emit('share')"
        />
        <template v-if="can(Capability.REQUEST_CHANGE) && ownerOnly && managed.length">
          <q-btn
            v-bind="action"
            :disable="busy"
            :label="$t('account.requests.prepare')"
            @click="editor = 'properties'"
          />
          <q-btn
            v-bind="action"
            :disable="busy"
            :label="$t('account.requests.other')"
            @click="editor = 'request'"
          />
        </template>
      </div>

      <h4 class="q-mt-md">{{ $t('account.bindings.title') }}</h4>
      <p v-if="!state.links.length" class="text-grey-8">{{ $t('account.bindings.none') }}</p>
      <q-list v-else separator>
        <q-item
          v-for="link in state.links"
          :key="link.kind + '/' + key(link.target)"
          class="q-px-none"
        >
          <q-item-section class="text-break">
            <q-item-label caption>{{
              $t(`account.bindings.roles.${AccountLinkKind[link.kind]}`)
            }}</q-item-label>
            <div class="row q-gutter-x-sm">
              <q-btn
                v-if="link.target"
                v-bind="inline"
                :label="name(link.target)"
                @click="emit('open', link.target)"
              />
              <q-btn
                v-if="bindingsEditable"
                v-bind="inline"
                color="negative"
                :disable="busy"
                :label="$t('account.bindings.remove')"
                @click="removal = { link, name: name(link.target) }"
              />
            </div>
          </q-item-section>
        </q-item>
      </q-list>

      <q-card flat bordered class="q-my-md">
        <q-expansion-item v-model="capabilitiesShown" :label="$t('account.capabilities.title')">
          <div v-if="capabilitiesShown" class="q-pa-md">
            <p class="text-grey-8">{{ $t('account.capabilities.hint') }}</p>
            <q-list separator>
              <q-item v-for="capability in CAPABILITIES" :key="capability" class="q-px-none">
                <q-item-section>
                  <q-item-label>{{
                    $t(`account.capabilities.names.${Capability[capability]}`)
                  }}</q-item-label>
                  <q-item-label caption>{{
                    $t(
                      can(capability)
                        ? 'account.capabilities.authorized'
                        : 'account.capabilities.unauthorized',
                    )
                  }}</q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
          </div>
        </q-expansion-item>
      </q-card>

      <h4>{{ $t('account.requests.title') }}</h4>
      <p class="text-grey-8">{{ $t('account.requests.hint') }}</p>
      <div v-for="request in state.requests" :key="request.operationId">
        <q-btn
          v-bind="inline"
          align="left"
          :disable="busy"
          :label="
            $t('account.requests.entry', {
              resource: name(request.target),
              state: requestState(request.state),
            })
          "
          @click="openRequest(request.operationId)"
        />
      </div>
      <q-btn
        v-if="state.requestsNext"
        v-bind="action"
        :disable="busy"
        :label="$t('account.requests.next')"
        @click="refreshAccount(state.requestsNext)"
      />
    </template>
    <q-skeleton v-else-if="!error" type="rect" height="160px" />

    <AccountMetadataEditor
      v-if="editor === 'metadata'"
      :recorded="metadata"
      :save="(next) => change({ metadata: next })"
      @close="editor = ''"
    />
    <AccountBindingEditor
      v-if="editor === 'binding' || removal"
      :account="item"
      :removal="removal"
      :save="changeBinding"
      @close="closeBinding"
    />
    <OwnerRequestEditor
      v-if="editor === 'properties'"
      :account="item.target"
      :working="context"
      :actor="actor"
      :definitions="definitions"
      @close="closeProperties"
      @saved="requestSaved"
      @recovered="requestChanged"
    />
    <ManualOwnerRequest
      v-if="editor === 'request'"
      :account="account"
      :resources="requestable"
      :working="context"
      @close="editor = ''"
      @saved="requestSaved"
    />
    <OwnerRequestReview
      v-if="selectedRequest"
      :request="selectedRequest"
      :resource="name(selectedRequest.operation?.target)"
      :definitions="definitions"
      :busy="busy"
      :outdated="refreshRequired"
      :error="error"
      :can-approve="selectedRequest.argumentsComplete && can(Capability.APPROVE_CHANGE)"
      :can-report="selectedRequest.argumentsComplete && can(Capability.EXECUTE_CHANGE)"
      @close="closeRequest"
      @refresh="refreshAccount()"
      @approve="transition(OwnerRequestAction.APPROVE)"
      @report="transition(OwnerRequestAction.REPORT, $event)"
    />
  </section>
</template>
