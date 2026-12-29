<script setup lang="ts">
import { ref, computed, watch, onBeforeUnmount, onMounted, nextTick } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, model, enumLabel, key, requestMessage, AssetKind, type AssetRef } from './api';
import AssetEditor from './AssetEditor.vue';
import RequirementQuestion from './RequirementQuestion.vue';
import { useCurrentRead } from '@/composables/use-current-read';
import { focusedControl } from '@/services/focused-control';
import { present } from '@/services/present';
const props = defineProps<{
  target: AssetRef;
  kind: AssetKind;
  working: model.WorkingContext;
  plan?: boolean;
  refreshing?: boolean;
  ownerActionDisabled?: boolean;
  view?: model.View;
  refresh?: () => Promise<void>;
  initialQuestion?: { query: model.EvaluateRequirements; label: string } | undefined;
}>();
const emit = defineEmits<{
  configure: [query: model.EvaluateRequirements];
  review: [conditions: model.FieldRequirement[]];
  ownerRequest: [account: AssetRef];
  question: [value: { query: model.EvaluateRequirements; label: string } | undefined];
}>();
const { t } = useI18n();
const busy = ref(false);
const error = ref('');
const result = ref<model.RequirementEvaluation>();
const question = ref<model.EvaluateRequirements | undefined>(props.initialQuestion?.query);
const refinement = ref<{ item: model.Item; field: string; question: string }>();
const saveNotice = ref('');
const resultHeading = ref<HTMLElement>();
const checkButton = ref<InstanceType<typeof RequirementQuestion>>();
let generation = 0;
let disposed = false;
let returnFocus: HTMLElement | undefined;
onBeforeUnmount(() => {
  disposed = true;
  generation++;
});
const contextKey = computed(() =>
  model.WorkingContext.toJsonString(
    model.WorkingContext.create(present({ ...props.working, expected: undefined })),
  ),
);
function invalidate() {
  generation++;
  result.value = undefined;
  error.value = '';
  busy.value = false;
}
// Observations change without a revision of the resource, so the answer follows the inventory.
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => result.value?.revision,
  busy: () => busy.value || !!props.refreshing,
  read: reevaluate,
});
let restorePending = !!props.initialQuestion;
function restoreQuestion() {
  if (!restorePending || props.refreshing || !question.value) return;
  restorePending = false;
  void evaluate(question.value);
}
watch(
  () => props.refreshing,
  (refreshing) => {
    if (refreshing) invalidate();
    else restoreQuestion();
  },
);
watch(contextKey, () => {
  invalidate();
  refinement.value = undefined;
  // A quick return can reuse the panel before the enclosing list clears it.
  question.value =
    key(props.working.focus) === key(props.target) ? props.initialQuestion?.query : undefined;
  restorePending = !!question.value;
  restoreQuestion();
});
const STATES: Partial<Record<model.RequirementState, 'satisfied' | 'failed'>> = {
  [model.RequirementState.SATISFIED]: 'satisfied',
  [model.RequirementState.FAILED]: 'failed',
};
const button = { class: 'q-mr-sm', outline: true, rounded: true, noCaps: true, color: 'primary' };
function moment(ms: bigint) {
  return new Date(Number(ms)).toLocaleString();
}
const questionLabel = ref(props.initialQuestion?.label ?? '');
const initialExpression = props.initialQuestion?.query.nodes[0]?.expression;
const initiallyOpen = !!props.initialQuestion;
onMounted(restoreQuestion);
function reviewFindings() {
  const fields =
    question.value?.nodes.flatMap((node) =>
      node.expression.oneofKind === 'field' ? [node.expression.field] : [],
    ) ?? [];
  if (fields.length) emit('review', fields);
}
/** Shows the answer to a question unless something newer has replaced its turn; then returns false. */
async function answer(query: model.EvaluateRequirements, turn: number) {
  try {
    const response = await call(
      { oneofKind: 'evaluateRequirements', evaluateRequirements: query },
      model.WorkingContext.create(present({ ...props.working, expected: undefined })),
    );
    if (disposed || turn !== generation) return false;
    if (response.oneofKind !== 'requirementEvaluation')
      throw Error(t('requirements.panel.unavailable'));
    result.value = response.requirementEvaluation;
    error.value = '';
    // A successful query can restrict a field without returning a transport error.
    if (result.value.results.some((entry) => entry.reason === model.RequirementReason.RESTRICTED))
      refinement.value = undefined;
  } catch (e) {
    if (disposed || turn !== generation) return false;
    result.value = undefined;
    error.value = requestMessage(e);
    const code = e instanceof Error && 'code' in e ? e.code : undefined;
    if (code === 'PERMISSION_DENIED' || code === 'NOT_FOUND') refinement.value = undefined;
  }
  return true;
}
async function evaluate(query: model.EvaluateRequirements, { restoreFocus = false } = {}) {
  if (props.refreshing) return;
  const turn = ++generation;
  busy.value = true;
  error.value = '';
  result.value = undefined;
  if (!(await answer(query, turn))) return;
  busy.value = false;
  if (restoreFocus) {
    await nextTick();
    resultHeading.value?.focus();
  }
}
/** Answers the same question again in the background; anything the person starts goes first. */
async function reevaluate() {
  return question.value && answer(question.value, generation);
}
async function clarify(entry: model.RequirementResult) {
  const query = question.value;
  if (
    props.refreshing ||
    !query ||
    !entry.field ||
    key(entry.target) !== key(props.target) ||
    props.kind !== AssetKind.DEVICE ||
    !entry.resolutions.includes(model.RequirementResolution.RECORD_FACT)
  )
    return;
  returnFocus = focusedControl();
  const turn = ++generation;
  busy.value = true;
  error.value = '';
  saveNotice.value = '';
  try {
    const reply = await call(
      {
        oneofKind: 'read',
        read: model.Read.create(present({ target: entry.target, acceptedField: entry.field })),
      },
      model.WorkingContext.create(present({ ...props.working, expected: undefined })),
    );
    if (disposed || turn !== generation || question.value !== query) return;
    if (
      reply.oneofKind !== 'detail' ||
      !reply.detail.item ||
      key(reply.detail.item.target) !== key(props.target)
    )
      throw Error(t('requirements.panel.factUnavailable'));
    refinement.value = {
      item: reply.detail.item,
      field: entry.field,
      question: questionLabel.value,
    };
  } catch (e) {
    if (!disposed && turn === generation) {
      error.value = requestMessage(e);
      const code = e instanceof Error && 'code' in e ? e.code : undefined;
      // Only explicit availability/deadline failures retain the dated answer, never ambiguous internal errors.
      if (code !== 'UNAVAILABLE' && code !== 'DEADLINE_EXCEEDED') result.value = undefined;
    }
  } finally {
    if (!disposed && turn === generation) busy.value = false;
  }
}
async function closeRefinement() {
  refinement.value = undefined;
  await nextTick();
  if (returnFocus?.isConnected) returnFocus.focus();
  else checkButton.value?.focusCheck();
}
async function recheck(saved = false, retainInput = false) {
  const query = question.value;
  const context = contextKey.value;
  if (!retainInput) refinement.value = undefined;
  if (saved) saveNotice.value = t('requirements.panel.saved');
  if (!query) return;
  if (saved && props.refresh) {
    busy.value = true;
    try {
      await props.refresh();
    } catch (e) {
      error.value = requestMessage(e);
      busy.value = false;
      return;
    }
  }
  if (!disposed && question.value === query && contextKey.value === context)
    await evaluate(query, { restoreFocus: true });
}
function changed() {
  restorePending = false;
  invalidate();
  question.value = undefined;
  saveNotice.value = '';
  emit('question', undefined);
}
async function check(condition: Omit<model.FieldRequirement, 'target'>, label: string) {
  if (props.refreshing) return;
  error.value = '';
  result.value = undefined;
  try {
    const query = model.EvaluateRequirements.create({
      anchor: props.target,
      root: 0,
      nodes: [
        { expression: { oneofKind: 'field', field: { target: props.target, ...condition } } },
      ],
    });
    questionLabel.value = label;
    if (props.plan) {
      emit('configure', query);
      return;
    }
    question.value = query;
    saveNotice.value = '';
    emit('question', { query, label });
    await evaluate(query);
  } catch (e) {
    error.value = requestMessage(e);
  }
}
</script>
<template>
  <q-card flat bordered class="requirements-panel q-my-md">
    <q-expansion-item
      :default-opened="initiallyOpen"
      :label="$t(plan ? 'requirements.panel.planTitle' : 'requirements.panel.title')"
    >
      <q-card-section class="q-gutter-y-md">
        <p>{{ $t(plan ? 'requirements.panel.planHint' : 'requirements.panel.hint') }}</p>
        <RequirementQuestion
          ref="checkButton"
          :kind="kind"
          :busy="busy"
          :disabled="refreshing"
          :plan="plan"
          :initial="initialExpression?.oneofKind === 'field' ? initialExpression.field : undefined"
          @check="check"
          @change="changed"
        />
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <p v-if="saveNotice" role="status">{{ saveNotice }}</p>
        <q-btn
          v-if="question && !result && !busy"
          v-bind="button"
          :disable="refreshing"
          :label="$t('requirements.panel.retry')"
          @click="recheck()"
        />
        <section
          v-if="result"
          class="q-gutter-y-sm text-break"
          aria-live="polite"
          :aria-label="$t('requirements.panel.result')"
        >
          <h3 ref="resultHeading" tabindex="-1">
            {{ $t(`requirements.panel.${STATES[result.state] ?? 'unknown'}`) }}
          </h3>
          <p>{{ questionLabel }}</p>
          <p>{{ enumLabel(model.RequirementReason, result.reason).replaceAll('_', ' ') }}</p>
          <p>
            {{
              $t('requirements.panel.evaluated', {
                revision: result.revision.toString(),
                at: moment(result.evaluatedAtMs),
              })
            }}
          </p>
          <q-btn
            v-if="
              kind === AssetKind.DEVICE &&
              result.results.some((entry) => !!entry.target && !!entry.field)
            "
            v-bind="button"
            :disable="busy || refreshing"
            :label="$t('requirements.panel.review')"
            @click="reviewFindings"
          />
          <template v-for="entry in result.results" :key="entry.semanticKey">
            <template v-if="entry.resolutions.includes(model.RequirementResolution.RECORD_FACT)">
              <q-btn
                v-if="kind === AssetKind.DEVICE"
                v-bind="button"
                :disable="busy || refreshing"
                :label="
                  $t(
                    entry.reason === model.RequirementReason.MISMATCH
                      ? 'requirements.panel.correct'
                      : 'requirements.panel.clarify',
                  )
                "
                @click="clarify(entry)"
              />
              <p v-else>{{ $t('requirements.panel.editHint') }}</p>
              <p v-if="entry.reason === model.RequirementReason.MISMATCH">
                {{ $t('requirements.panel.shortageHint') }}
              </p>
            </template>
            <q-btn
              v-if="
                entry.target && entry.resolutions.includes(model.RequirementResolution.OWNER_ACTION)
              "
              v-bind="button"
              :disable="busy || refreshing || ownerActionDisabled"
              :label="$t('requirements.panel.ownerAction')"
              @click="emit('ownerRequest', entry.target)"
            />
            <q-list v-if="entry.evidence.length" dense>
              <q-item v-for="evidence in entry.evidence" :key="evidence.source" class="q-px-none">
                <q-item-section>
                  <q-item-label>
                    {{
                      $t('requirements.panel.source', {
                        origin: $t(
                          evidence.observedAtMs === undefined
                            ? 'requirements.panel.accepted'
                            : 'requirements.panel.observed',
                        ),
                        source: evidence.source,
                      })
                    }}
                    <template v-if="evidence.observedAtMs !== undefined">{{
                      $t('requirements.panel.sampledAt', { at: moment(evidence.observedAtMs) })
                    }}</template>
                    <template v-if="evidence.validUntilMs !== undefined">{{
                      $t('requirements.panel.validUntil', { at: moment(evidence.validUntilMs) })
                    }}</template>
                  </q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
          </template>
        </section>
      </q-card-section>
    </q-expansion-item>
    <AssetEditor
      v-if="refinement"
      :item="refinement.item"
      :definitions="[]"
      :field-mask="[refinement.field]"
      :question="refinement.question"
      :working="working"
      :view="view ?? model.View.OVERVIEW"
      @close="closeRefinement"
      @saved="recheck(true)"
      @recheck="recheck(false, $event)"
    />
  </q-card>
</template>
