<script setup lang="ts">
import { computed, reactive, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, model, key, text } from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { useFieldErrors } from '@/composables/use-field-errors';
import { useRules } from '@/composables/use-rules';
import { provenNotCommitted } from '@/services/mutation-outcome';
import { present } from '@/services/present';

const props = defineProps<{
  account: model.Item;
  resources: { item: model.Item; name: string }[];
  working: model.WorkingContext;
}>();
const emit = defineEmits<{ close: []; saved: [request: model.OwnerRequestState] }>();
const { t } = useI18n();
const { required, chosen, future } = useRules();

const control = { outlined: true, dense: true };
const input = reactive({
  target: null as string | null,
  change: '',
  field: 'description',
  value: '',
  deadline: '',
});
const options = computed(() =>
  props.resources.map(({ item, name }) => ({ value: key(item.target), label: name })),
);
const changeRules = [
  ...required,
  (value: string) => /^[A-Za-z0-9_.-]+$/.test(value) || t('account.manualRequest.changeFormat'),
];

/** Set while its outcome is unknown: only the same request may then be sent again. */
const pending = ref<model.OwnerRequest>();
const { fieldErrors, refuse, clear } = useFieldErrors(() => ['change', input.field]);
const { busy, error, exclusively } = useExclusive(refuse);

function refusal(field: string) {
  const message = fieldErrors.value[field];
  return { error: message ? true : null, errorMessage: message };
}
function request() {
  const resource = props.resources.find(({ item }) => key(item.target) === input.target)?.item;
  return model.OwnerRequest.create(
    present({
      action: model.OwnerRequestAction.CREATE,
      account: props.account.target,
      accountRevision: props.account.revision,
      target: resource?.target,
      targetRevision: resource?.revision,
      change: input.change,
      arguments: [text(input.field, input.value)],
      retryKey: crypto.randomUUID(),
      expiresAtMs: BigInt(Date.parse(input.deadline)),
    }),
  );
}
function submit() {
  return exclusively(async () => {
    const ownerRequest = (pending.value ??= request());
    try {
      const result = await call({ oneofKind: 'ownerRequest', ownerRequest }, props.working);
      if (result.oneofKind !== 'ownerRequest') throw Error(t('account.unavailable'));
      emit('saved', result.ownerRequest);
    } catch (e) {
      if (provenNotCommitted(e)) pending.value = undefined;
      throw e;
    }
  });
}
</script>

<template>
  <Dialog :title="$t('account.requests.other')" @close="emit('close')">
    <q-form @submit="submit">
      <q-card-section class="q-gutter-y-md">
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <h3 class="q-mb-none">{{ $t('account.manualRequest.exact') }}</h3>
        <q-select
          v-model="input.target"
          v-bind="control"
          emit-value
          map-options
          :disable="!!pending"
          :options="options"
          :label="$t('account.manualRequest.target')"
          :rules="chosen"
          lazy-rules
        />
        <q-input
          v-model="input.change"
          v-bind="{ ...control, ...refusal('change') }"
          maxlength="64"
          :disable="!!pending"
          :label="$t('account.manualRequest.change')"
          :rules="changeRules"
          lazy-rules
          @update:model-value="clear('change')"
        />
        <q-input
          v-model="input.field"
          v-bind="control"
          maxlength="64"
          :disable="!!pending"
          :label="$t('account.manualRequest.field')"
          :rules="required"
          lazy-rules
        />
        <q-input
          v-model="input.value"
          v-bind="{ ...control, ...refusal(input.field) }"
          maxlength="4096"
          :disable="!!pending"
          :label="$t('account.manualRequest.value')"
          :rules="required"
          lazy-rules
          @update:model-value="clear(input.field)"
        />
        <q-input
          v-model="input.deadline"
          v-bind="control"
          type="datetime-local"
          :disable="!!pending"
          :label="$t('account.manualRequest.deadline')"
          :rules="future"
          lazy-rules
        />
        <p class="text-grey-8">{{ $t('account.manualRequest.hint') }}</p>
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
          :label="$t(pending ? 'account.manualRequest.retry' : 'account.manualRequest.save')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
