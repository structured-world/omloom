<script setup lang="ts">
import { computed, defineAsyncComponent, reactive } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { model } from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { useFieldErrors } from '@/composables/use-field-errors';
import { useRules } from '@/composables/use-rules';
import { present } from '@/services/present';

// The phone number metadata is large and only needed once a form is open.
const LocatorInput = defineAsyncComponent(() => import('./LocatorInput.vue'));

const props = defineProps<{
  recorded: model.AccountMetadata | undefined;
  save: (metadata: model.AccountMetadata) => Promise<void>;
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const { required, chosen } = useRules();

const control = { outlined: true, dense: true };
const { UNSPECIFIED, EMAIL, DOMAIN } = model.LocatorKind;
const { ADMINISTRATION, PROGRAMMATIC } = model.ExternalAccountKind;
const delegations = [
  model.AccountDelegation.UNSPECIFIED,
  model.AccountDelegation.OWNER_ONLY,
  model.AccountDelegation.SCOPED,
].map((value) => ({
  value,
  label: t(`account.metadata.delegations.${model.AccountDelegation[value]}`),
}));
const kinds = [ADMINISTRATION, PROGRAMMATIC].map((value) => ({
  value,
  label: t(`account.kinds.${model.ExternalAccountKind[value]}`),
}));

const recorded = model.AccountMetadata.create(props.recorded ?? {});
const draft = reactive({
  issuer: recorded.issuer,
  subject: recorded.subject,
  kind: recorded.kind || null,
  delegation: recorded.delegation,
  login: recorded.login ?? '',
  sender: recorded.sender ?? '',
  senderKind: recorded.senderKind,
  credentialBindingId: recorded.credentialBindingId ?? '',
  recoveryRoute: recorded.recoveryRoute ?? '',
  recoveryRouteKind: recorded.recoveryRouteKind,
});

const FIELDS = [
  'issuer',
  'subject',
  'login',
  'sender',
  'credential_binding_id',
  'recovery_route',
] as const;
type Refusable = (typeof FIELDS)[number];
const at = (field: Refusable) => `metadata.${field}`;
const { fieldErrors, refuse, clear } = useFieldErrors(() => FIELDS.map(at));
const { busy, error, exclusively } = useExclusive(refuse);
const refusals = computed(
  () =>
    Object.fromEntries(
      FIELDS.map((field) => {
        const message = fieldErrors.value[at(field)];
        return [field, { error: message ? true : null, errorMessage: message }];
      }),
    ) as Record<Refusable, { error: true | null; errorMessage: string | undefined }>,
);

/** Without a value nothing is typed, so an emptied field gives up its type as well. */
function locate(field: 'sender' | 'recoveryRoute', value: string) {
  draft[field] = value;
  if (!value) draft[`${field}Kind`] = UNSPECIFIED;
  clear(at(field === 'sender' ? 'sender' : 'recovery_route'));
}
function submit() {
  return exclusively(() =>
    props.save(
      model.AccountMetadata.create(
        present({
          ...draft,
          kind: draft.kind ?? model.ExternalAccountKind.UNSPECIFIED,
          login: draft.login || undefined,
          sender: draft.sender || undefined,
          credentialBindingId: draft.credentialBindingId || undefined,
          recoveryRoute: draft.recoveryRoute || undefined,
        }),
      ),
    ),
  );
}
</script>

<template>
  <Dialog :title="$t('account.metadata.title')" @close="emit('close')">
    <q-form @submit="submit">
      <q-card-section class="q-gutter-y-md">
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <p class="text-grey-8">{{ $t('account.metadata.hint') }}</p>
        <q-input
          v-model="draft.issuer"
          v-bind="{ ...control, ...refusals.issuer }"
          maxlength="256"
          :readonly="!!recorded.issuer"
          :label="$t('account.metadata.issuer')"
          :rules="required"
          lazy-rules
          @update:model-value="clear(at('issuer'))"
        />
        <q-input
          v-model="draft.subject"
          v-bind="{ ...control, ...refusals.subject }"
          maxlength="256"
          :readonly="!!recorded.subject"
          :label="$t('account.metadata.subject')"
          :rules="required"
          lazy-rules
          @update:model-value="clear(at('subject'))"
        />
        <q-select
          v-model="draft.kind"
          v-bind="control"
          emit-value
          map-options
          :options="kinds"
          :label="$t('account.metadata.kind')"
          :rules="chosen"
          lazy-rules
        />
        <q-select
          v-model="draft.delegation"
          v-bind="control"
          emit-value
          map-options
          :options="delegations"
          :label="$t('account.metadata.delegation')"
        />
        <q-input
          v-model="draft.login"
          v-bind="{ ...control, ...refusals.login }"
          maxlength="256"
          :label="$t('account.metadata.login')"
          @update:model-value="clear(at('login'))"
        />
        <LocatorInput
          v-model:kind="draft.senderKind"
          :model-value="draft.sender"
          :label="$t('account.metadata.sender')"
          :allowed="[UNSPECIFIED, EMAIL, DOMAIN]"
          :refusal="refusals.sender.errorMessage"
          @update:model-value="locate('sender', $event)"
          @update:kind="clear(at('sender'))"
        />
        <q-input
          v-model="draft.credentialBindingId"
          v-bind="{ ...control, ...refusals.credential_binding_id }"
          maxlength="36"
          :label="$t('account.metadata.credentialBinding')"
          @update:model-value="clear(at('credential_binding_id'))"
        />
        <LocatorInput
          v-model:kind="draft.recoveryRouteKind"
          :model-value="draft.recoveryRoute"
          :label="$t('account.metadata.recoveryRoute')"
          :refusal="refusals.recovery_route.errorMessage"
          @update:model-value="locate('recoveryRoute', $event)"
          @update:kind="clear(at('recovery_route'))"
        />
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('account.close')"
          @click="emit('close')"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t('account.metadata.save')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
