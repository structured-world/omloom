<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { exportFile } from 'quasar';
import ResponsibilityEditor from './ResponsibilityEditor.vue';
import ResponsibilityImport from './ResponsibilityImport.vue';
import { call, model, type AssetRef } from './api';
import { useCurrentRead } from '@/composables/use-current-read';
import { useExclusive } from '@/composables/use-exclusive';
import { present } from '@/services/present';

const props = defineProps<{ item: model.Item; working: model.WorkingContext }>();
const emit = defineEmits<{ changed: []; open: [target: AssetRef] }>();
const { t } = useI18n();
const { busy, error, exclusively, quietly } = useExclusive();

const action = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const { CLAIMED_OWNER, OPERATOR, BENEFICIARY, ACCOUNT_CONTROLLER, CREATOR } =
  model.ResponsibilityFacet;
const FACETS = [CLAIMED_OWNER, OPERATOR, BENEFICIARY, ACCOUNT_CONTROLLER, CREATOR];

const state = ref<model.ResponsibilityState>();
const edited = ref<model.ResponsibilityFacet>();
const importing = ref(false);

const context = computed(() =>
  model.WorkingContext.create(present({ ...props.working, expected: state.value?.revision })),
);
// The form replaces a whole assignment, so a hidden part would be cleared unseen.
const editable = computed(() =>
  FACETS.filter(
    (facet) => state.value?.writable.includes(facet) && state.value.fullyReadable.includes(facet),
  ),
);
const restricted = computed(() =>
  state.value?.writable.some((facet) => !state.value?.fullyReadable.includes(facet)),
);
const facetName = (facet: model.ResponsibilityFacet) => model.ResponsibilityFacet[facet];
const status = (value: model.ResponsibilityStatus) =>
  t(`responsibility.statuses.${model.ResponsibilityStatus[value]}`);

async function read(includeSources = false) {
  const result = await call(
    {
      oneofKind: 'responsibility',
      responsibility: model.Responsibility.create(
        present({
          target: props.item.target,
          action: model.ResponsibilityAction.READ,
          includeSources,
        }),
      ),
    },
    context.value,
  );
  if (result.oneofKind !== 'responsibility') throw Error(t('responsibility.unavailable'));
  return result.responsibility;
}
function show(next: model.ResponsibilityState) {
  state.value = next;
}
const load = async (includeSources = false) => show(await read(includeSources));
const refresh = () => exclusively(() => load());
onMounted(refresh);
defineExpose({ refresh });
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => state.value?.revision,
  busy: () => busy.value,
  read: () => quietly(read, show),
});

function edit(facet: model.ResponsibilityFacet) {
  return exclusively(async () => {
    await load(true);
    edited.value = facet;
  });
}
function saved(next: model.ResponsibilityState) {
  state.value = next;
  edited.value = undefined;
  emit('changed');
}
async function currentContext() {
  await load();
  return context.value;
}
function imported() {
  importing.value = false;
  emit('changed');
  void refresh();
}
function download() {
  if (!state.value) return;
  const { AssignmentMode, ResponsibilityAction, ResponsibilityTransfer } = model;
  const changes = state.value.assignments.filter(
    (a) => a.mode !== AssignmentMode.INHERIT || a.sourceRelation !== undefined,
  );
  const entries = changes.length
    ? [
        model.Responsibility.create(
          present({
            target: props.item.target,
            expected: state.value.item?.revision,
            changes,
            action: ResponsibilityAction.APPLY,
          }),
        ),
      ]
    : [];
  const written = exportFile(
    'responsibility.json',
    JSON.stringify(
      ResponsibilityTransfer.toJson(ResponsibilityTransfer.create({ entries })),
      null,
      2,
    ),
    'application/json',
  );
  if (written !== true) error.value = written.message;
}
</script>

<template>
  <section :aria-label="$t('responsibility.region')">
    <h3>{{ $t('responsibility.title') }}</h3>
    <p class="text-grey-8">{{ $t('responsibility.hint') }}</p>
    <q-banner v-if="error" role="alert" rounded class="bg-negative text-white q-mb-md">{{
      error
    }}</q-banner>
    <template v-if="state">
      <dl>
        <template v-for="entry in state.effective" :key="entry.facet">
          <dt>{{ $t(`responsibility.facets.${facetName(entry.facet)}`) }}</dt>
          <dd>
            <template v-if="entry.party">
              <div class="text-weight-medium">{{ entry.party.name }}</div>
              <div class="text-caption">
                {{
                  $t('responsibility.partyDetail', {
                    status: status(entry.status),
                    issuer: entry.party.issuer,
                    subject: entry.party.subject,
                  })
                }}
              </div>
            </template>
            <div v-else>{{ status(entry.status) }}</div>
            <q-btn
              v-if="entry.source"
              flat
              rounded
              no-caps
              color="primary"
              :label="$t('responsibility.source')"
              @click="emit('open', entry.source)"
            />
            <div v-if="entry.contact">
              {{ $t('responsibility.contact', { contact: entry.contact }) }}
            </div>
          </dd>
        </template>
      </dl>
      <p v-if="restricted" class="text-grey-8">{{ $t('responsibility.restricted') }}</p>
      <div class="row q-gutter-sm">
        <q-btn
          v-for="facet in editable"
          :key="facet"
          v-bind="action"
          :disable="busy"
          :label="$t(`responsibility.edit.${facetName(facet)}`)"
          @click="edit(facet)"
        />
        <q-btn v-bind="action" :label="$t('responsibility.export')" @click="download" />
        <q-btn
          v-if="state.writable.length"
          v-bind="action"
          :label="$t('responsibility.import')"
          @click="importing = true"
        />
      </div>
    </template>
    <q-skeleton v-else-if="!error" type="rect" height="160px" />
    <ResponsibilityEditor
      v-if="edited !== undefined && state && item.target"
      :target="item.target"
      :facet="edited"
      :state="state"
      :working="context"
      @close="edited = undefined"
      @saved="saved"
    />
    <ResponsibilityImport
      v-if="importing"
      :context="currentContext"
      @close="importing = false"
      @saved="imported"
    />
  </section>
</template>
