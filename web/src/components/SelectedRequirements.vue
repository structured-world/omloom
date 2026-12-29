<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import {
  call,
  model,
  key,
  display,
  requestMessage,
  evaluateFieldGroup,
  isAccessFailure,
  resourceName,
  enumLabel,
  AssetKind,
  type AssetRef,
} from './api';
import { factName } from './equipment-fields';
import Dialog from './FormDialog.vue';
import RequirementQuestion from './RequirementQuestion.vue';
import AssetEditor from './AssetEditor.vue';
import ImportEditor from './ImportEditor.vue';
import CommonFactEditor from './CommonFactEditor.vue';
import { present } from '@/services/present';
const props = defineProps<{
  items: model.Item[];
  working: model.WorkingContext;
  definitions: model.Definition[];
  findings?: model.FieldRequirement[] | undefined;
}>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();
const button = { outline: true, rounded: true, noCaps: true, color: 'primary' };
/** One evaluation carries at most this many conditions beside the node that joins them. */
const MAX_CONDITIONS = 63;
// The reviewed population belongs to this view, independently of the list's filters and refreshes.
const items = props.items.map((item) => model.Item.create(item));
const working = model.WorkingContext.create(present({ ...props.working, expected: undefined }));
const conditions = ref<model.FieldRequirement[]>([]);
type Answer = { result: model.RequirementResult; revision: bigint; evaluatedAtMs: bigint };
const answers = ref(new Map<string, Answer>());
const labels = ref(new Map<string, string>());
const error = ref('');
const busy = ref(false);
const importing = ref(false);
const adding = ref(true);
const notice = ref('');
const revision = ref<bigint>();
type Draft = { id: string; item: model.Item; field: string; question: string };
const drafts = ref<Draft[]>([]);
const active = ref<string>();
const writing = ref(false);
const draftIds = computed(() => new Set(drafts.value.map((draft) => draft.id)));
const deniedFields = ref(new Set<string>());
const suspended = ref(false);
const heading = ref<HTMLElement>();
const sharedField = ref<string>();
const sharedBusy = ref(false);
let sharedAccessChanged = false;
const sharedUnconfirmed = new Set<string>();
let generation = 0;
let disposed = false;
let reviewAnchor: string | undefined;
onBeforeUnmount(() => {
  disposed = true;
  generation++;
});
function identity(condition: model.FieldRequirement) {
  return model.FieldRequirement.toJsonString(condition);
}
function fieldKey(target: AssetRef | undefined, field: string | undefined) {
  return `${key(target)}:${field}`;
}
function factKey(condition: model.FieldRequirement) {
  return `${fieldKey(condition.target, condition.expected?.name)}:${condition.layer}`;
}
function questionLabel(condition: model.FieldRequirement) {
  const expected = condition.expected;
  return t('requirements.question.asked', {
    fact: factName(expected?.name ?? ''),
    comparison: enumLabel(model.RequirementComparison, condition.comparison).toLowerCase(),
    value: display(expected),
    layer: enumLabel(model.RequirementLayer, condition.layer).toLowerCase(),
  });
}
function moment(ms: bigint) {
  return new Date(Number(ms)).toLocaleString();
}
const rows = computed(() => {
  const result = new Map<
    string,
    {
      id: string;
      target: AssetRef;
      item: model.Item;
      field: string;
      conditions: model.FieldRequirement[];
    }
  >();
  for (const condition of conditions.value) {
    const item = items.find((i) => key(i.target) === key(condition.target));
    if (!item?.target || !condition.expected) continue;
    const id = factKey(condition);
    let row = result.get(id);
    if (!row) {
      row = { id, target: item.target, item, field: condition.expected.name, conditions: [] };
      result.set(id, row);
    }
    row.conditions.push(condition);
  }
  return [...result.values()];
});
const sharedGroups = computed(() => {
  const groups = new Map<string, { condition: model.FieldRequirement; label: string }[]>();
  for (const row of rows.value) {
    const condition = row.conditions.find((c) => c.layer === model.RequirementLayer.ACCEPTED);
    if (!condition) continue;
    let members = groups.get(row.field);
    if (!members) {
      members = [];
      groups.set(row.field, members);
    }
    members.push({
      condition,
      label: restricted(row)
        ? t('selectedRequirements.unavailableMember', { number: members.length + 1 })
        : t('selectedRequirements.member', { name: name(row), id: row.target.assetId.slice(-8) }),
    });
  }
  return groups;
});
function result(condition: model.FieldRequirement) {
  return answers.value.get(identity(condition))?.result;
}
function checkedAt(condition: model.FieldRequirement) {
  const answer = answers.value.get(identity(condition));
  if (answer)
    return t('selectedRequirements.checked', {
      reason: enumLabel(model.RequirementReason, answer.result.reason).toLowerCase(),
      revision: answer.revision.toString(),
      at: moment(answer.evaluatedAtMs),
    });
}
function editable(row: (typeof rows.value)[number]) {
  return (
    !suspended.value &&
    !restricted(row) &&
    (draftIds.value.has(row.id) ||
      row.conditions.some((c) =>
        result(c)?.resolutions.includes(model.RequirementResolution.RECORD_FACT),
      ))
  );
}
function current(row: (typeof rows.value)[number]) {
  return result(row.conditions[0]!)?.evidence ?? [];
}
function restricted(row: (typeof rows.value)[number]) {
  return deniedFields.value.has(fieldKey(row.target, row.field));
}
function discardRestrictedDrafts() {
  const denied = new Set(rows.value.filter(restricted).map((row) => row.id));
  if (denied.size) notice.value = '';
  drafts.value = drafts.value.filter((draft) => !denied.has(draft.id));
  if (active.value && denied.has(active.value)) active.value = undefined;
}
function mismatch(row: (typeof rows.value)[number]) {
  return row.conditions.some((c) => result(c)?.reason === model.RequirementReason.MISMATCH);
}
function name(row: (typeof rows.value)[number]) {
  return (
    resourceName(row.item) || t('selectedRequirements.device', { id: row.target.assetId.slice(-8) })
  );
}
function suspendReview() {
  suspended.value = true;
  answers.value = new Map();
  notice.value = '';
  revision.value = undefined;
}
async function evaluate(selected: model.FieldRequirement[]) {
  if (suspended.value) selected = conditions.value;
  if (!selected.length) return;
  const fullReview = selected.length === conditions.value.length;
  const turn = ++generation;
  busy.value = true;
  error.value = '';
  // Invalidate affected answers first, so an old success cannot survive an unsuccessful refresh.
  const next = new Map(answers.value);
  for (const condition of selected) next.delete(identity(condition));
  answers.value = next;
  try {
    const { reply, anchor } = await evaluateFieldGroup(selected, working, {
      retryAnchors: fullReview,
      preferredAnchor: fullReview ? reviewAnchor : undefined,
      onAccessFailure() {
        if (disposed || turn !== generation) return false;
        if (!suspended.value) suspendReview();
      },
    });
    if (disposed || turn !== generation) return;
    if (reply.oneofKind !== 'requirementEvaluation')
      throw Error(t('selectedRequirements.errors.unavailable'));
    if (fullReview) reviewAnchor = anchor;
    const updated = new Map(answers.value);
    const checkedFields = new Set<string>();
    const restrictedFields = new Set<string>();
    for (const entry of reply.requirementEvaluation.results) {
      const condition = selected[entry.node];
      if (!condition) continue;
      const field = fieldKey(condition.target, condition.expected?.name);
      checkedFields.add(field);
      if (entry.reason === model.RequirementReason.RESTRICTED) restrictedFields.add(field);
      else
        updated.set(identity(condition), {
          result: entry,
          revision: reply.requirementEvaluation.revision,
          evaluatedAtMs: reply.requirementEvaluation.evaluatedAtMs,
        });
    }
    // Field-read authority is shared by accepted and observed evidence.
    const denied = new Set(deniedFields.value);
    for (const field of checkedFields) denied.delete(field);
    for (const field of restrictedFields) denied.add(field);
    if (denied.size) {
      for (const condition of conditions.value) {
        if (denied.has(fieldKey(condition.target, condition.expected?.name)))
          updated.delete(identity(condition));
      }
    }
    deniedFields.value = denied;
    answers.value = updated;
    revision.value = reply.requirementEvaluation.revision;
    // Revocation removes protected values and retained drafts, not just their edit buttons.
    discardRestrictedDrafts();
    suspended.value = false;
  } catch (e) {
    if (!disposed && turn === generation) {
      error.value = requestMessage(e);
      if (isAccessFailure(e)) {
        if (!fullReview) {
          await evaluate(conditions.value);
          return;
        }
        deniedFields.value = new Set(
          selected.map((condition) => fieldKey(condition.target, condition.expected?.name)),
        );
        discardRestrictedDrafts();
        suspended.value = false;
      }
    }
  } finally {
    if (!disposed && turn === generation) busy.value = false;
  }
}
async function check(condition: Omit<model.FieldRequirement, 'target'>, label: string) {
  if (conditions.value.length + items.length > MAX_CONDITIONS) {
    error.value = t('selectedRequirements.errors.conditions', { max: MAX_CONDITIONS });
    return;
  }
  const added = items.flatMap((item) =>
    item.target ? [model.FieldRequirement.create({ ...condition, target: item.target })] : [],
  );
  const unique = added.filter(
    (c) => !conditions.value.some((old) => identity(old) === identity(c)),
  );
  conditions.value.push(...unique);
  const next = new Map(labels.value);
  for (const c of unique) next.set(identity(c), label);
  labels.value = next;
  adding.value = false;
  await evaluate(unique);
}
async function edit(row: (typeof rows.value)[number]) {
  if (writing.value || busy.value || !editable(row)) return;
  if (draftIds.value.has(row.id)) {
    active.value = row.id;
    return;
  }
  const turn = ++generation;
  busy.value = true;
  error.value = '';
  try {
    const reply = await call(
      {
        oneofKind: 'read',
        read: model.Read.create({ target: row.target, acceptedField: row.field }),
      },
      working,
    );
    if (disposed || turn !== generation) return;
    if (
      reply.oneofKind !== 'detail' ||
      key(reply.detail.item?.target) !== key(row.target) ||
      !reply.detail.item
    )
      throw Error(t('selectedRequirements.factUnavailable'));
    drafts.value.push({
      id: row.id,
      item: reply.detail.item,
      field: row.field,
      question: row.conditions
        .map((c) => labels.value.get(identity(c)) ?? questionLabel(c))
        .join('; '),
    });
    active.value = row.id;
  } catch (e) {
    if (!disposed && turn === generation) {
      error.value = requestMessage(e);
      await evaluate(row.conditions);
    }
  } finally {
    if (!disposed && turn === generation) busy.value = false;
  }
}
async function focusRow(id?: string) {
  await nextTick();
  const button = id ? document.getElementById(`fact-${id}`) : undefined;
  (button ?? heading.value)?.focus();
}
async function finish(id: string, saved: boolean) {
  const index = rows.value.findIndex((row) => row.id === id);
  const row = rows.value[index];
  if (!row) return;
  active.value = undefined;
  drafts.value = drafts.value.filter((d) => d.id !== id);
  if (saved) {
    notice.value = t('selectedRequirements.saved', { fact: factName(row.field), name: name(row) });
    emit('saved');
  }
  // The same accepted edit can affect several layers, but cannot refresh source observations.
  await evaluate(
    conditions.value.filter(
      (c) => key(c.target) === key(row.target) && c.expected?.name === row.field,
    ),
  );
  const next = rows.value
    .slice(index + 1)
    .find((candidate) => !draftIds.value.has(candidate.id) && editable(candidate));
  await focusRow(next?.id);
  if (next) await edit(next);
}
async function defer() {
  const id = active.value;
  if (!id || writing.value) return;
  active.value = undefined;
  const index = rows.value.findIndex((row) => row.id === id);
  const next = rows.value
    .slice(index + 1)
    .find((row) => !draftIds.value.has(row.id) && editable(row));
  await focusRow(next?.id);
  if (next) await edit(next);
}
async function closeEditor(id: string) {
  drafts.value = drafts.value.filter((d) => d.id !== id);
  active.value = undefined;
  await focusRow(id);
}
async function recheck(id: string, unresolved: boolean) {
  const row = rows.value.find((row) => row.id === id);
  if (unresolved) {
    if (row) await evaluate(row.conditions);
  } else await finish(id, false);
}
async function imported() {
  importing.value = false;
  emit('saved');
  notice.value = t('selectedRequirements.imported');
  await evaluate(conditions.value);
  await focusRow();
}
async function closeShared() {
  const field = sharedField.value;
  sharedField.value = undefined;
  if (sharedAccessChanged) {
    sharedAccessChanged = false;
    suspendReview();
    await evaluate(conditions.value);
  } else if (sharedUnconfirmed.size)
    await evaluate(
      conditions.value.filter(
        (condition) =>
          condition.expected?.name === field && sharedUnconfirmed.has(key(condition.target)),
      ),
    );
  sharedUnconfirmed.clear();
  await focusRow();
}
async function sharedSaved(targets: AssetRef[]) {
  const field = sharedField.value;
  const affected = new Set([...sharedUnconfirmed, ...targets.map(key)]);
  sharedUnconfirmed.clear();
  sharedField.value = undefined;
  notice.value = t('selectedRequirements.sharedChecking');
  emit('saved');
  if (sharedAccessChanged) {
    sharedAccessChanged = false;
    suspendReview();
  }
  await evaluate(
    conditions.value.filter(
      (condition) => condition.expected?.name === field && affected.has(key(condition.target)),
    ),
  );
  notice.value = t('selectedRequirements.shared');
  await focusRow();
}
onMounted(async () => {
  if (
    !items.length ||
    items.length > MAX_CONDITIONS ||
    items.some((item) => item.kind !== AssetKind.DEVICE || !item.target)
  ) {
    error.value = t('selectedRequirements.errors.devices', { max: MAX_CONDITIONS });
    return;
  }
  if (props.findings) {
    if (
      props.findings.length > MAX_CONDITIONS ||
      props.findings.some(
        (c) => !items.some((item) => key(item.target) === key(c.target)) || !c.expected,
      )
    ) {
      error.value = t('selectedRequirements.errors.findings');
      return;
    }
    conditions.value = [
      ...new Map(
        props.findings.map((c) => [identity(c), model.FieldRequirement.create(c)]),
      ).values(),
    ];
    adding.value = false;
    await evaluate(conditions.value);
  }
});
</script>
<template>
  <Dialog
    :title="$t('selectedRequirements.title')"
    :dismissible="!writing && !sharedBusy"
    @close="sharedField ? closeShared() : emit('close')"
  >
    <CommonFactEditor
      v-if="sharedField"
      :key="sharedField"
      :field="sharedField"
      :members="sharedGroups.get(sharedField)!"
      :working="working"
      @busy="sharedBusy = $event"
      @access-changed="sharedAccessChanged = true"
      @unconfirmed="$event.forEach((target) => sharedUnconfirmed.add(key(target)))"
      @close="closeShared"
      @saved="sharedSaved"
    />
    <q-card-section v-show="!sharedField" class="q-gutter-y-md">
      <h3 ref="heading" tabindex="-1">
        {{ $t('selectedRequirements.selected', { count: items.length }) }}
      </h3>
      <p>{{ $t('selectedRequirements.hint') }}</p>
      <RequirementQuestion
        v-if="adding"
        :kind="AssetKind.DEVICE"
        :busy="busy"
        :disabled="suspended || writing || !!active"
        @check="check"
      />
      <div class="row q-gutter-sm">
        <q-btn
          v-if="conditions.length && !adding"
          v-bind="button"
          :disable="suspended || busy || writing || !!active"
          :label="$t('selectedRequirements.add')"
          @click="adding = true"
        />
        <q-btn
          v-if="conditions.length"
          v-bind="button"
          :disable="busy || writing"
          :label="$t('selectedRequirements.refresh')"
          @click="evaluate(conditions)"
        />
        <q-btn
          v-bind="button"
          :disable="suspended || busy || writing || !!active"
          :label="$t('selectedRequirements.import')"
          @click="importing = true"
        />
        <template v-if="!suspended">
          <template v-for="[field, members] in sharedGroups" :key="field">
            <q-btn
              v-if="members.length > 1"
              v-bind="button"
              :disable="busy || writing || !!active"
              :label="$t('selectedRequirements.share', { fact: factName(field) })"
              @click="sharedField = field"
            />
          </template>
        </template>
      </div>
      <p v-if="notice" role="status">{{ notice }}</p>
      <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
        error
      }}</q-banner>
      <p v-if="busy" role="status">{{ $t('selectedRequirements.checking') }}</p>
      <p v-if="revision !== undefined">
        {{ $t('selectedRequirements.revision', { revision: revision.toString() }) }}
      </p>
      <p v-if="suspended && !busy" role="status">{{ $t('selectedRequirements.suspended') }}</p>
      <q-list v-if="!suspended" class="q-gutter-y-md">
        <q-card
          v-for="row in rows"
          :key="row.id"
          role="listitem"
          flat
          bordered
          class="fact-review-row text-break"
          :class="{ 'is-current': active === row.id }"
        >
          <q-card-section>
            <h4>
              {{ restricted(row) ? $t('selectedRequirements.unavailableFact') : name(row) }}
              <small v-if="!restricted(row)" class="text-grey-8">{{ factName(row.field) }}</small>
            </h4>
            <p v-if="restricted(row)">{{ $t('selectedRequirements.factUnavailable') }}</p>
            <div v-else class="row q-col-gutter-md">
              <div class="fact-current col-12 col-sm-5">
                <strong>{{ $t('selectedRequirements.current') }}</strong>
                <div v-if="!current(row).length">
                  {{
                    $t(
                      result(row.conditions[0]!)
                        ? 'selectedRequirements.unknown'
                        : 'selectedRequirements.notChecked',
                    )
                  }}
                </div>
                <p v-for="(evidence, i) in current(row)" :key="i">
                  {{
                    evidence.value
                      ? display(evidence.value)
                      : $t('selectedRequirements.valueUnavailable')
                  }}
                  <small class="block text-grey-8">
                    {{
                      $t(
                        evidence.observedAtMs === undefined
                          ? 'selectedRequirements.accepted'
                          : 'selectedRequirements.observed',
                        { source: evidence.source },
                      )
                    }}
                    <template v-if="evidence.validUntilMs !== undefined">{{
                      $t('selectedRequirements.validUntil', { at: moment(evidence.validUntilMs) })
                    }}</template>
                  </small>
                </p>
              </div>
              <q-list class="fact-conditions col-12 col-sm-7">
                <q-item
                  v-for="condition in row.conditions"
                  :key="identity(condition)"
                  class="q-pa-none q-mb-sm"
                >
                  <q-item-section>
                    <span>{{ labels.get(identity(condition)) ?? questionLabel(condition) }}</span>
                    <strong class="text-capitalize">{{
                      result(condition)
                        ? enumLabel(model.RequirementState, result(condition)!.state).toLowerCase()
                        : $t('selectedRequirements.notChecked')
                    }}</strong>
                    <small v-if="result(condition)" class="text-grey-8">{{
                      checkedAt(condition)
                    }}</small>
                  </q-item-section>
                </q-item>
              </q-list>
            </div>
          </q-card-section>
          <q-card-actions v-if="editable(row)" class="q-px-md q-pt-none q-pb-md">
            <q-btn
              :id="`fact-${row.id}`"
              v-bind="button"
              :disable="busy || writing || (!!active && active !== row.id)"
              :label="
                $t(
                  `selectedRequirements.${draftIds.has(row.id) ? 'resume' : mismatch(row) ? 'correct' : 'clarify'}`,
                )
              "
              @click="edit(row)"
            />
            <p v-if="draftIds.has(row.id) && active !== row.id" class="q-ma-none">
              {{ $t('selectedRequirements.deferred') }}
            </p>
          </q-card-actions>
        </q-card>
      </q-list>
      <template v-for="draft in drafts" :key="draft.id">
        <section
          v-show="!suspended && active === draft.id"
          :aria-label="$t('selectedRequirements.editor')"
        >
          <q-separator />
          <AssetEditor
            inline
            :inactive="suspended || active !== draft.id"
            :item="draft.item"
            :definitions="definitions"
            :field-mask="[draft.field]"
            :question="draft.question"
            :working="present({ ...working, focus: draft.item.target })"
            :view="model.View.HARDWARE"
            save-next
            @pending="writing = $event"
            @saved="finish(draft.id, true)"
            @recheck="recheck(draft.id, $event)"
            @close="closeEditor(draft.id)"
          />
          <q-btn
            flat
            rounded
            no-caps
            color="primary"
            :disable="writing || busy"
            :label="$t('selectedRequirements.defer')"
            @click="defer"
          />
        </section>
      </template>
    </q-card-section>
    <ImportEditor
      v-if="importing"
      :definitions="definitions"
      :working="working"
      @close="importing = false"
      @saved="imported"
    />
  </Dialog>
</template>
