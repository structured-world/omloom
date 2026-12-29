<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import {
  call,
  display,
  evaluateFieldGroup,
  key,
  model,
  requestMessage,
  typedField,
  type AssetRef,
  type Field,
} from './api';
import { factName } from './equipment-fields';
import EquipmentField from './EquipmentField.vue';
import { useFieldErrors } from '@/composables/use-field-errors';

const props = defineProps<{
  field: string;
  members: { condition: model.FieldRequirement; label: string }[];
  working: model.WorkingContext;
}>();
const emit = defineEmits<{
  close: [];
  busy: [boolean];
  saved: [targets: AssetRef[]];
  accessChanged: [];
  unconfirmed: [targets: AssetRef[]];
}>();
const { t } = useI18n();

const included = ref(new Set(props.members.map((member) => key(member.condition.target))));
const selected = computed(() =>
  props.members.filter((member) => included.value.has(key(member.condition.target))),
);
const DESCRIPTION_MODES = ['preserve', 'set', 'clear'] as const;
const descriptionMode = ref<(typeof DESCRIPTION_MODES)[number]>('preserve');
const descriptionModes = computed(() =>
  DESCRIPTION_MODES.map((value) => ({ value, label: t(`commonFact.changes.${value}`) })),
);
const description = ref('');
const equipment = ref<Field>();
const valid = ref(true);
const proposed = computed(() =>
  props.field === 'description'
    ? descriptionMode.value === 'preserve'
      ? undefined
      : typedField(
          props.field,
          model.FieldType.TEXT,
          description.value,
          descriptionMode.value === 'clear',
        )
    : valid.value
      ? equipment.value
      : undefined,
);
const busy = ref(false);
const error = ref('');
const { fieldErrors, refuse, clear } = useFieldErrors(() =>
  descriptionMode.value === 'set' ? ['description'] : [],
);
const uncertain = ref(false);
const inaccessible = ref(new Set<string>());
type ReviewRow = {
  id: string;
  before: Field | undefined;
  source: string | undefined;
  allowed: boolean;
};
const preview = ref<{ revision: bigint; rows: ReviewRow[]; reviewedDraft: boolean }>();
const canApply = computed(
  () => !!preview.value?.reviewedDraft && preview.value.rows.every((row) => row.allowed),
);
const after = computed(() => display(proposed.value));
const heading = ref<HTMLElement>();
const reviewHeading = ref<HTMLElement>();
let preferredAnchor: string | undefined;
onMounted(() => heading.value?.focus());

function invalidate() {
  preview.value = undefined;
  error.value = '';
  clear('description');
}
function include(id: string, value: boolean) {
  if (value) included.value.add(id);
  else included.value.delete(id);
  invalidate();
}
function setBusy(value: boolean) {
  busy.value = value;
  emit('busy', value);
}
/** After an unconfirmed save the current values can be read even while the draft is invalid. */
async function review(validDraft: boolean) {
  const reviewedDraft = validDraft && !!proposed.value;
  if (busy.value || (!uncertain.value && !reviewedDraft) || !selected.value.length) return;
  invalidate();
  const fields = selected.value.map((member) => member.condition);
  setBusy(true);
  let anchorDenied = false;
  try {
    const { reply, anchor } = await evaluateFieldGroup(fields, props.working, {
      preferredAnchor,
      onAccessFailure() {
        if (anchorDenied) return;
        anchorDenied = true;
        for (const field of fields) inaccessible.value.add(key(field.target));
        emit('accessChanged');
      },
    });
    if (reply.oneofKind !== 'requirementEvaluation') throw Error(t('commonFact.errors.facts'));
    preferredAnchor = anchor;
    const { revision, results } = reply.requirementEvaluation;
    const byNode = new Map(results.map((result) => [result.node, result]));
    const rows = fields.map((condition, index) => {
      const id = key(condition.target);
      const result = byNode.get(index);
      const readable =
        result &&
        key(result.target) === id &&
        result.field === props.field &&
        result.reason !== model.RequirementReason.RESTRICTED;
      if (readable) inaccessible.value.delete(id);
      else inaccessible.value.add(id);
      return {
        id,
        before: readable ? result.evidence[0]?.value : undefined,
        source: readable ? result.evidence[0]?.source : undefined,
        allowed: !!readable && result.fieldWritable,
      };
    });
    if (rows.some((row) => inaccessible.value.has(row.id))) emit('accessChanged');
    preview.value = { revision, rows, reviewedDraft };
    await nextTick();
    reviewHeading.value?.focus();
  } catch (failure) {
    error.value = requestMessage(failure);
  } finally {
    setBusy(false);
  }
}
async function apply() {
  const check = preview.value;
  const change = proposed.value;
  if (busy.value || !check || !canApply.value || !change) return;
  const targets = selected.value.flatMap((member) =>
    member.condition.target ? [member.condition.target] : [],
  );
  setBusy(true);
  try {
    const reply = await call(
      {
        oneofKind: 'bulk',
        bulk: model.Bulk.create({
          targets,
          expected: check.revision,
          changes: [change],
          sharedFact: true,
        }),
      },
      { ...props.working, expected: check.revision },
    );
    if (reply.oneofKind !== 'mutation') throw Error(t('commonFact.errors.result'));
    emit('saved', targets);
  } catch (failure) {
    invalidate();
    const code = failure instanceof Error && 'code' in failure ? failure.code : undefined;
    if (
      ![
        'ABORTED',
        'PERMISSION_DENIED',
        'NOT_FOUND',
        'INVALID_ARGUMENT',
        'RESOURCE_EXHAUSTED',
        'FAILED_PRECONDITION',
      ].includes(String(code))
    ) {
      uncertain.value = true;
      emit('unconfirmed', targets);
    }
    if (code === 'PERMISSION_DENIED' || code === 'NOT_FOUND') {
      for (const target of targets) inaccessible.value.add(key(target));
      emit('accessChanged');
    }
    error.value = uncertain.value ? t('commonFact.errors.unconfirmed') : refuse(failure);
  } finally {
    setBusy(false);
  }
}
</script>

<template>
  <section class="q-pa-md" :aria-label="$t('commonFact.region')">
    <h3 ref="heading" tabindex="-1" class="text-h6 q-mt-none">
      {{ $t('commonFact.title', { field: factName(field) }) }}
    </h3>
    <p>{{ $t('commonFact.hint') }}</p>
    <q-form
      class="q-gutter-y-md"
      :no-error-focus="uncertain"
      @submit="review(true)"
      @validation-error="review(false)"
    >
      <q-card flat bordered role="group" :aria-label="$t('commonFact.members')">
        <q-card-section class="column">
          <div class="text-subtitle2">{{ $t('commonFact.members') }}</div>
          <q-checkbox
            v-for="(member, index) in members"
            :key="key(member.condition.target)"
            :model-value="included.has(key(member.condition.target))"
            :disable="busy"
            :label="
              inaccessible.has(key(member.condition.target))
                ? $t('commonFact.unavailableMember', { number: index + 1 })
                : member.label
            "
            @update:model-value="include(key(member.condition.target), $event)"
          />
        </q-card-section>
      </q-card>
      <div role="group" class="q-gutter-y-sm" :aria-label="$t('commonFact.value')">
        <template v-if="field === 'description'">
          <q-select
            v-model="descriptionMode"
            outlined
            dense
            emit-value
            map-options
            :disable="busy"
            :label="$t('commonFact.change')"
            :options="descriptionModes"
            @update:model-value="invalidate"
          />
          <q-input
            v-if="descriptionMode === 'set'"
            v-model="description"
            outlined
            dense
            maxlength="2048"
            :disable="busy"
            :label="$t('commonFact.description')"
            :error="fieldErrors.description ? true : null"
            :error-message="fieldErrors.description"
            @update:model-value="invalidate"
          />
        </template>
        <EquipmentField
          v-else
          :name="field"
          focused
          allow-clear
          :disabled="busy"
          @change="
            equipment = $event;
            invalidate();
          "
          @valid="
            valid = $event;
            invalidate();
          "
        />
      </div>
      <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
        error
      }}</q-banner>
      <p v-if="uncertain && preview" role="status">{{ $t('commonFact.currentOnly') }}</p>
      <q-btn
        type="submit"
        outline
        rounded
        no-caps
        color="primary"
        :loading="busy"
        :disable="busy || (!uncertain && !proposed) || !selected.length"
        :label="$t(uncertain ? 'commonFact.reviewCurrent' : 'commonFact.reviewChange')"
      />
      <template v-if="preview">
        <h4 ref="reviewHeading" tabindex="-1" class="text-subtitle1">
          {{ $t('commonFact.review', { count: preview.rows.length }) }}
        </h4>
        <q-list bordered separator class="rounded-borders">
          <q-item v-for="(row, index) in preview.rows" :key="row.id">
            <q-item-section class="text-break">
              <q-item-label class="text-weight-medium">{{
                inaccessible.has(row.id) ? $t('commonFact.unavailableFact') : selected[index]?.label
              }}</q-item-label>
              <q-item-label v-if="!row.allowed">{{ $t('commonFact.excluded') }}</q-item-label>
              <template v-else>
                <q-item-label>{{
                  $t('commonFact.before', {
                    value: row.before ? display(row.before) : $t('commonFact.unknown'),
                  })
                }}</q-item-label>
                <q-item-label v-if="row.source" caption>{{
                  $t('commonFact.authority', { source: row.source })
                }}</q-item-label>
                <q-item-label v-if="preview.reviewedDraft">{{
                  $t('commonFact.after', { value: after })
                }}</q-item-label>
              </template>
            </q-item-section>
          </q-item>
        </q-list>
        <q-btn
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy || !canApply"
          :label="$t('commonFact.apply')"
          @click="apply"
        />
      </template>
      <q-btn
        flat
        rounded
        no-caps
        color="primary"
        :disable="busy"
        :label="$t('commonFact.back')"
        @click="emit('close')"
      />
    </q-form>
  </section>
</template>
