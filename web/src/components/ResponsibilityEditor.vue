<script setup lang="ts">
import { computed, defineAsyncComponent, reactive, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, model, display, type AssetRef } from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { useFieldErrors } from '@/composables/use-field-errors';
import { useRules } from '@/composables/use-rules';
import { present } from '@/services/present';

// The phone number metadata is large and only needed once a form is open.
const LocatorInput = defineAsyncComponent(() => import('./LocatorInput.vue'));

const props = defineProps<{
  target: AssetRef;
  facet: model.ResponsibilityFacet;
  state: model.ResponsibilityState;
  working: model.WorkingContext;
}>();
const emit = defineEmits<{ close: []; saved: [state: model.ResponsibilityState] }>();
const { t } = useI18n();
const { required } = useRules();

const control = { outlined: true, dense: true };
const { EXPLICIT, INHERIT, UNASSIGNED } = model.AssignmentMode;
const { CLAIMED_OWNER, OPERATOR } = model.ResponsibilityFacet;
const facetName = model.ResponsibilityFacet[props.facet];

const assignment = props.state.assignments.find((a) => a.facet === props.facet);
const mode = ref(assignment?.mode ?? EXPLICIT);
const party = reactive(model.PartyRef.create(assignment?.party ?? { kind: model.PartyKind.TEAM }));
const contact = ref(assignment?.contact ?? '');
const contactKind = ref(assignment?.contactKind ?? model.LocatorKind.UNSPECIFIED);
const source = ref<string | null>(assignment?.sourceRelation ?? null);
const preview = ref<model.ResponsibilityState>();
let prepared: model.Responsibility | undefined;

const modes = [
  EXPLICIT,
  ...([CLAIMED_OWNER, OPERATOR].includes(props.facet) ? [INHERIT] : []),
  UNASSIGNED,
].map((value) => ({
  value,
  label: t(`responsibility.editor.modes.${model.AssignmentMode[value]}`),
}));
const partyKinds = [
  model.PartyKind.INDIVIDUAL,
  model.PartyKind.ORGANIZATION,
  model.PartyKind.TEAM,
].map((value) => ({ value, label: t(`responsibility.editor.kinds.${model.PartyKind[value]}`) }));
const sources = props.state.sources.filter((s) => s.facets.includes(props.facet));
const sourceOptions = sources.map((s) => ({
  value: s.relation?.relationId,
  label: t('responsibility.editor.sourceOption', {
    name: display(s.parent?.fields.find((f) => f.name === 'name')),
    id: s.parent?.target?.assetId,
  }),
}));
const effective = computed(() => {
  const entry = preview.value?.effective.find((e) => e.facet === props.facet);
  return (
    entry?.party?.name ??
    t(
      `responsibility.statuses.${model.ResponsibilityStatus[entry?.status ?? model.ResponsibilityStatus.UNKNOWN]}`,
    )
  );
});

/** The form submits one change, so the server locates every refusal in the first. */
const at = (field: string) => `changes[0].${field}`;
const { fieldErrors, refuse, clear } = useFieldErrors(() =>
  mode.value === EXPLICIT ? ['party.issuer', 'party.subject', 'party.name', 'contact'].map(at) : [],
);
const { busy, error, exclusively } = useExclusive(refuse);
watch([contact, contactKind], () => clear(at('contact')));

function refusal(field: string) {
  const message = fieldErrors.value[at(field)];
  return { error: message ? true : null, errorMessage: message };
}
function change() {
  if (mode.value === EXPLICIT) {
    return model.ResponsibilityAssignment.create(
      present({
        facet: props.facet,
        mode: mode.value,
        party: { ...party },
        contact: contact.value || undefined,
        contactKind: contact.value ? contactKind.value : model.LocatorKind.UNSPECIFIED,
      }),
    );
  }
  const relation =
    mode.value === INHERIT
      ? sources.find((s) => s.relation?.relationId === source.value)?.relation
      : undefined;
  return model.ResponsibilityAssignment.create(
    present({
      facet: props.facet,
      mode: mode.value,
      sourceRelation: relation?.relationId,
      sourceRevision: relation?.revision,
    }),
  );
}
async function send(responsibility: model.Responsibility) {
  const result = await call({ oneofKind: 'responsibility', responsibility }, props.working);
  if (result.oneofKind !== 'responsibility') throw Error(t('responsibility.unavailable'));
  return result.responsibility;
}
function review() {
  return exclusively(async () => {
    const request = model.Responsibility.create(
      present({
        target: props.target,
        expected: props.state.item?.revision,
        changes: [change()],
        action: model.ResponsibilityAction.PREVIEW,
      }),
    );
    preview.value = await send(request);
    prepared = request;
  });
}
function apply() {
  return exclusively(async () => {
    if (!prepared) return;
    try {
      emit('saved', await send({ ...prepared, action: model.ResponsibilityAction.APPLY }));
    } catch (e) {
      preview.value = undefined;
      throw e;
    }
  });
}
</script>

<template>
  <Dialog :title="$t(`responsibility.edit.${facetName}`)" @close="emit('close')">
    <q-form @submit="preview ? apply() : review()">
      <q-card-section v-if="preview" class="q-gutter-y-md">
        <h3 class="q-mb-none">{{ $t('responsibility.editor.result') }}</h3>
        <p class="text-break">
          {{
            $t('responsibility.editor.effective', {
              facet: $t(`responsibility.facets.${facetName}`),
              value: effective,
            })
          }}
        </p>
        <p class="text-grey-8">
          {{ $t('responsibility.editor.basis', { revision: state.revision.toString() }) }}
        </p>
      </q-card-section>
      <q-card-section v-else class="q-gutter-y-md">
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <q-select
          v-model="mode"
          v-bind="control"
          emit-value
          map-options
          :options="modes"
          :label="$t('responsibility.editor.mode')"
        />
        <template v-if="mode === EXPLICIT">
          <q-select
            v-model="party.kind"
            v-bind="control"
            emit-value
            map-options
            :options="partyKinds"
            :label="$t('responsibility.editor.kind')"
          />
          <q-input
            v-model="party.issuer"
            v-bind="{ ...control, ...refusal('party.issuer') }"
            maxlength="256"
            :label="$t('responsibility.editor.issuer')"
            :rules="required"
            lazy-rules
            @update:model-value="clear(at('party.issuer'))"
          />
          <q-input
            v-model="party.subject"
            v-bind="{ ...control, ...refusal('party.subject') }"
            maxlength="256"
            :label="$t('responsibility.editor.subject')"
            :rules="required"
            lazy-rules
            @update:model-value="clear(at('party.subject'))"
          />
          <q-input
            v-model="party.name"
            v-bind="{ ...control, ...refusal('party.name') }"
            maxlength="160"
            :label="$t('responsibility.editor.name')"
            :rules="required"
            lazy-rules
            @update:model-value="clear(at('party.name'))"
          />
          <LocatorInput
            v-model="contact"
            v-model:kind="contactKind"
            :label="$t('responsibility.editor.contact')"
            :refusal="fieldErrors[at('contact')]"
          />
        </template>
        <template v-if="mode === INHERIT">
          <q-select
            v-model="source"
            v-bind="control"
            clearable
            emit-value
            map-options
            :options="sourceOptions"
            :label="$t('responsibility.editor.source')"
            :hint="$t('responsibility.editor.sourceHint')"
          />
          <p class="text-grey-8">{{ $t('responsibility.editor.inheritHint') }}</p>
        </template>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-if="preview"
          outline
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t('responsibility.back')"
          @click="preview = undefined"
        />
        <q-btn
          v-else
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('responsibility.cancel')"
          @click="emit('close')"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t(preview ? 'responsibility.editor.apply' : 'responsibility.editor.review')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
