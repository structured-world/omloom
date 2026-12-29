<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { exportFile } from 'quasar';
import { useI18n } from 'vue-i18n';
import { useRoute, useRouter } from 'vue-router';
import {
  AssetKind as K,
  call,
  enumLabel,
  input,
  key,
  model,
  requestMessage,
  type AssetRef,
} from './api';
import { firstFreeUnit } from './material-unit';
import PhysicalElevation, { type Drop } from './PhysicalElevation.vue';
import PhysicalMaterials from './PhysicalMaterials.vue';
import PlacementSearch from './PlacementSearch.vue';
import PlanBill from './PlanBill.vue';
import PlannedSteps from './PlannedSteps.vue';
import ReceivedDevice from './ReceivedDevice.vue';
import ReplacementQuality from './ReplacementQuality.vue';
import type { Face } from './physical-elevation';
import { MAX_STEPS, dropStep, outstanding, placementKey } from './physical-plan';
import { micrometres, millimetres, signedMicrometres, upperMicrometres } from './physical-units';
import { adjacentRackUnit, offsetAllocation, rackAllocation, rackUnitAt } from './rack-grid';
import { useCurrentRead } from '@/composables/use-current-read';
import { usePhysicalRules } from '@/composables/use-physical-rules';
import { useRules } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{
  target: AssetRef;
  kind: K;
  working: model.WorkingContext;
  definitions: model.Definition[];
  inactive?: boolean;
}>();
const emit = defineEmits<{ changed: []; open: [target: AssetRef] }>();
const { t } = useI18n();
const router = useRouter();
const route = useRoute();
const { required, future: inFuture } = useRules();
const { explain, length, coordinate, rackUnit } = usePhysicalRules();

const {
  PhysicalPlanState: PlanState,
  PhysicalStepState: StepState,
  PhysicalWiringIntent: Intent,
  RequirementState,
} = model;
const AXES = ['x', 'y', 'z'] as const;
const PAGE_SIZE = 25;
/** Without a sourced grid the position is an offset; this many units exceed any enclosure. */
const LAST_OFFSET = 999;
const UNIT_MM = 44.45;
/** Actions that change the inventory, so the surrounding page has to read it again. */
const WRITES: model.Physical['action']['oneofKind'][] = [
  'save',
  'reserve',
  'complete',
  'cancel',
  'receive',
  'reviewReplacement',
];

const control = { outlined: true, dense: true, lazyRules: true };
const selection = { ...control, emitValue: true, mapOptions: true };
const button = { rounded: true, noCaps: true, color: 'primary' };

/* Requests run one at a time and say what came of them. */
const expanded = ref(false);
const loaded = ref(false);
const busy = ref(false);
const error = ref('');
const notice = ref('');
const view = ref(model.PhysicalView.create());
const revision = ref(props.working.expected);
const current = computed(() =>
  model.WorkingContext.create(present({ ...props.working, expected: revision.value })),
);
let changed = false;
/** Counts the person's requests: a background read that one of them overtakes is dropped. */
let requests = 0;

async function run(action: () => void | Promise<void>) {
  if (busy.value || props.inactive) return false;
  requests++;
  changed = false;
  busy.value = true;
  error.value = '';
  notice.value = '';
  try {
    await action();
    // Refresh before enabling actions so the parent refresh cannot disable the next click.
    if (changed && view.value.revision !== revision.value) await refresh(false);
    return true;
  } catch (failure) {
    error.value = explain(failure);
    return false;
  } finally {
    busy.value = false;
    if (changed) emit('changed');
  }
}
/** Shows why an entry is refused; nothing is requested. */
function attempt(action: () => void) {
  error.value = '';
  try {
    action();
  } catch (failure) {
    error.value = explain(failure);
  }
}
function acceptRevision(value: bigint) {
  if (value !== revision.value) {
    assessment.value = undefined;
    hypotheses.value.clear();
    clearQuality();
  }
  revision.value = value;
}
async function ask(action: model.Physical['action']) {
  const response = await call({ oneofKind: 'physical', physical: { action } }, current.value);
  if (response.oneofKind !== 'physical') throw Error(t('physicalPlanner.errors.unavailable'));
  return response.physical;
}
async function invoke(action: model.Physical['action']) {
  const answer = await ask(action);
  if (WRITES.includes(action.oneofKind) && answer.revision !== revision.value) changed = true;
  acceptRevision(answer.revision);
  if (answer.plan) planItems.value = answer.items;
  return answer;
}

/* The enclosure and the saved plans. */
const plans = ref<model.PhysicalPlanSummary[]>([]);
const nextPlans = ref<string>();
const planList = (after?: string): model.Physical['action'] => ({
  oneofKind: 'list',
  list: present({ after, limit: PAGE_SIZE }),
});
const enclosure = (after?: string): model.Physical['action'] => ({
  oneofKind: 'read',
  read: present({ enclosure: props.target, occupants: true, after }),
});
const endList = (after?: string): model.Physical['action'] => ({
  oneofKind: 'cableEnds',
  cableEnds: present({ cable: props.target, after }),
});
function showPlans(reply: model.PhysicalView) {
  plans.value = reply.plans;
  nextPlans.value = reply.next;
}
async function summaries(after?: string) {
  showPlans(await invoke(planList(after)));
}
async function refresh(resetGrid = true, after?: string) {
  view.value = await invoke(enclosure(after));
  if (resetGrid && rackGrid.value) unit.value = String(rackGrid.value.firstUnit);
  if (props.kind === K.CABLE) await loadEnds();
}
async function open() {
  if (loaded.value) return;
  await run(async () => {
    await refresh();
    await summaries();
    loaded.value = true;
    const requested = route.query.physicalPlan;
    if (typeof requested !== 'string') return;
    try {
      acceptPlan((await invoke({ oneofKind: 'load', load: { id: requested, revision: 0n } })).plan);
    } catch (failure) {
      if (route.query.physicalPlan === requested)
        await router.replace({ path: '/', query: { ...route.query, physicalPlan: undefined } });
      throw failure;
    }
  });
}
watch(expanded, (shown) => {
  if (shown) void open();
});
watch(
  () => props.inactive,
  (inactive) => {
    if (inactive || loaded.value || typeof route.query.physicalPlan !== 'string') return;
    expanded.value = true;
    void open();
  },
  { immediate: true },
);

let followError = '';
/** Shows what others have changed around the plan, which stays editable meanwhile. */
async function follow() {
  const before = requests;
  let failure = '';
  try {
    const seen = await ask(enclosure());
    const listed = await ask(planList());
    const ends = props.kind === K.CABLE ? await ask(endList()) : undefined;
    if (before !== requests) return false;
    acceptRevision(seen.revision);
    view.value = seen;
    showPlans(listed);
    if (ends) showEnds(ends);
  } catch (e) {
    if (before !== requests) return false;
    failure = explain(e);
  }
  // Why the person's own request failed stays on the screen.
  if (error.value === followError) error.value = failure;
  followError = failure;
  return true;
}
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => (loaded.value ? view.value.revision : undefined),
  busy: () => busy.value || !!props.inactive,
  read: follow,
});

/* The plan being edited. */
const plan = ref<model.PhysicalPlan>();
const planItems = ref<model.Item[]>([]);
const name = ref('');
const savedCurrent = ref(false);
/** A new value gives the plan its own form, without the errors of the previous one. */
const planForm = ref(0);
const assessment = ref<{
  state: model.RequirementState;
  reason: model.RequirementReason;
  revision: bigint;
}>();

watch(
  [plan, name],
  () => {
    assessment.value = undefined;
    savedCurrent.value = false;
  },
  { deep: true, flush: 'sync' },
);
function acceptPlan(value: model.PhysicalPlan | undefined) {
  if (!value) throw Error(t('physicalPlanner.errors.planMissing'));
  plan.value = value;
  name.value = value.name;
  savedCurrent.value = true;
  receiptDraftConflict.value = false;
}
/** Applies an edit; an edited plan is a draft again. */
function amend(changes: Partial<model.PhysicalPlan>) {
  plan.value = model.PhysicalPlan.create({
    ...plan.value,
    name: name.value,
    state: PlanState.DRAFT,
    ...changes,
  });
}
function addStep(action: model.PhysicalStep['action'], items: (model.Item | undefined)[]) {
  const steps = plan.value?.steps ?? [];
  if (steps.length >= MAX_STEPS)
    throw Error(t('physicalPlanner.errors.stepLimit', { most: MAX_STEPS }));
  amend({ steps: [...steps, model.PhysicalStep.create({ state: StepState.PLANNED, action })] });
  for (const item of items)
    if (item && !planItems.value.some((known) => key(known.target) === key(item.target)))
      planItems.value.push(item);
}
function removeStep(index: number) {
  attempt(() => {
    if (!plan.value) return;
    if (!dropStep(plan.value, index)) throw Error(t('physicalPlanner.errors.dependent'));
    hypotheses.value.clear();
    performed.value = [];
    notPerformed.value = [];
  });
}
// A changed control has not been evaluated, so the previous check result no longer applies.
function updateControl(step: model.PhysicalStep, changedControl: model.PlanControl) {
  step.control = changedControl;
  step.readiness = model.PlanReadiness.UNSPECIFIED;
  delete step.checkedState;
  delete step.checkedReason;
}
function rememberItem(item: model.Item) {
  const index = planItems.value.findIndex((known) => key(known.target) === key(item.target));
  if (index === -1) planItems.value.push(item);
  else planItems.value[index] = item;
}
function newPlan() {
  receiptUnit.value = undefined;
  receiptDraftConflict.value = false;
  plan.value = undefined;
  name.value = '';
  planForm.value++;
  resetReport();
}
async function load(saved: model.PhysicalPlanSummary) {
  await run(async () => {
    acceptPlan(
      (await invoke({ oneofKind: 'load', load: { id: saved.id, revision: saved.revision } })).plan,
    );
    planForm.value++;
    resetReport();
  });
}
function draft() {
  if (!plan.value) throw Error(t('physicalPlanner.errors.empty'));
  return { ...plan.value, name: name.value };
}
async function save() {
  await run(async () => {
    const reviewed = draft();
    if (receiptDraftConflict.value) throw Error(t('physicalPlanner.errors.receiptConflict'));
    acceptPlan((await invoke({ oneofKind: 'save', save: { plan: reviewed } })).plan);
    notice.value = t('physicalPlanner.notices.saved');
    await summaries();
  });
}
async function preview() {
  await run(async () => {
    const {
      state,
      reason,
      revision: checkedAt,
    } = await invoke({ oneofKind: 'preview', preview: { plan: draft() } });
    assessment.value = { state, reason, revision: checkedAt };
  });
}
function planKey(basis: 'current' | 'stop'): model.PhysicalPlanKey {
  if (!plan.value?.id) throw Error(t('physicalPlanner.errors.saveFirst'));
  if (basis === 'current' && !savedCurrent.value)
    throw Error(t('physicalPlanner.errors.saveDraft'));
  return { id: plan.value.id, revision: plan.value.revision };
}
async function exportPlan() {
  await run(async () => {
    const response = await invoke({ oneofKind: 'load', load: planKey('current') });
    if (!response.plan) throw Error(t('physicalPlanner.errors.planUnavailable'));
    const data = {
      format: 'omloom.physical-plan.v1',
      plan: model.PhysicalPlan.toJson(response.plan),
      items: response.items.map((item) => model.Item.toJson(item)),
    };
    const result = exportFile(
      'physical-plan.json',
      JSON.stringify(data, null, 2),
      'application/json',
    );
    if (result !== true) throw result;
  });
}

const status = computed(() => {
  if (busy.value) return t('physicalPlanner.updating');
  if (notice.value || !assessment.value) return notice.value;
  const { state, reason } = assessment.value;
  if (state === RequirementState.SATISFIED) return t('physicalPlanner.assessment.satisfied');
  if (state === RequirementState.FAILED) return t('physicalPlanner.assessment.failed');
  return t('physicalPlanner.assessment.unknown', {
    reason: words(model.RequirementReason, reason),
  });
});
const words = (names: Record<number, string>, value: number) =>
  enumLabel(names, value).replaceAll('_', ' ');
const editable = computed(() => !plan.value || plan.value.state === PlanState.DRAFT);
const receivable = computed(
  () =>
    !!plan.value &&
    [PlanState.DRAFT, PlanState.RESERVED, PlanState.PARTIAL].includes(plan.value.state),
);
const installable = computed(
  () =>
    !!plan.value &&
    ([PlanState.RESERVED, PlanState.PARTIAL, PlanState.CANCELLED].includes(plan.value.state) ||
      (plan.value.state === PlanState.DRAFT && actualReport.value)),
);
const stoppable = computed(
  () => !!plan.value && ![PlanState.COMPLETED, PlanState.CANCELLED].includes(plan.value.state),
);

const labels = computed(() => {
  const names = new Map<string, string>();
  for (const items of [sourceView.value?.items, view.value.items, planItems.value]) {
    for (const item of items ?? []) {
      const known = input(item.fields.find((field) => field.name === 'name'));
      if (known) names.set(key(item.target), known);
      else names.delete(key(item.target));
    }
  }
  return names;
});
const nameOf = (target: AssetRef | undefined) => labels.value.get(key(target));
function placementTitle({ material, item }: model.PhysicalPlacement) {
  const requested = material && plan.value?.materials[material.material];
  if (material && requested)
    return t('physicalPlanner.requestedUnit', { name: requested.name, unit: material.unit + 1 });
  return (material ? undefined : nameOf(item)) ?? t('physicalPlanner.nameUnavailable');
}

/* Reviews of replacement events. */
const hypotheses = ref(new Map<number, model.PhysicalReplacementHypothesis>());
const quality = ref<model.PhysicalReplacementQuality[]>();
const qualityNext = ref<string>();
const qualityScope = computed(() => props.working.roots.map(key).sort().join('|'));
function clearQuality() {
  quality.value = undefined;
  qualityNext.value = undefined;
}
watch(qualityScope, clearQuality);
async function loadQuality(after?: string) {
  await run(async () => {
    const scope = qualityScope.value;
    const reply = await invoke({
      oneofKind: 'replacementQuality',
      replacementQuality: present({ after }),
    });
    if (scope !== qualityScope.value) return;
    quality.value = reply.replacementQuality;
    qualityNext.value = reply.next;
  });
}
async function reviewReplacement(
  index: number,
  decision?: model.PhysicalReplacementDecision,
  reason = model.PhysicalReplacementReason.UNSPECIFIED,
  basis?: string,
) {
  await run(async () => {
    const reply = await invoke({
      oneofKind: 'reviewReplacement',
      reviewReplacement: present({
        plan: planKey('current'),
        step: index,
        decision,
        reason,
        basis,
      }),
    });
    acceptPlan(reply.plan);
    if (reply.replacementHypothesis) hypotheses.value.set(index, reply.replacementHypothesis);
    if (decision === undefined) return;
    notice.value = t('physicalPlanner.notices.judged');
    clearQuality();
  });
}

/* Requested materials and receipts of actual devices. */
const NO_MATERIALS: model.PhysicalMaterial[] = [];
const receiptUnit = ref<{ material: number; unit: number; sharedReference?: string | undefined }>();
const receiptDraftConflict = ref(false);
const future = ref<model.PhysicalMaterialUnit>();
const materialUses = computed(() =>
  (plan.value?.steps ?? []).flatMap(({ action }) =>
    action.oneofKind === 'placement' && action.placement.material
      ? [action.placement.material]
      : [],
  ),
);

function updateMaterials(materials: model.PhysicalMaterial[]) {
  future.value = undefined;
  amend({ materials });
}
function removeMaterial(index: number) {
  attempt(() => {
    if (!plan.value) return;
    if (materialUses.value.some((use) => use.material === index))
      throw Error(t('physicalPlanner.errors.materialPlaced'));
    // A removed or shifted index cannot silently retarget a reviewed receipt.
    if (receiptUnit.value && index <= receiptUnit.value.material) receiptUnit.value = undefined;
    plan.value.materials = plan.value.materials.filter((_, line) => line !== index);
    for (const use of materialUses.value) if (use.material > index) use.material--;
    future.value = undefined;
  });
}
async function receiveMaterial(material: number, allocation: model.PhysicalMaterialAllocation) {
  await run(async () => {
    const reply = await invoke({
      oneofKind: 'receive',
      receive: { plan: planKey('current'), material, allocation },
    });
    changed = true;
    acceptPlan(reply.plan);
    performed.value = [];
    notPerformed.value = [];
    notice.value = t('physicalPlanner.notices.allocated');
  });
}
async function openReceived(target: AssetRef) {
  if (!plan.value?.id) return;
  await router.replace({ path: '/', query: { ...route.query, physicalPlan: plan.value.id } });
  emit('open', target);
}
function startReceipt(material: number, unitIndex: number) {
  error.value = '';
  try {
    if (!receivable.value) throw Error(t('physicalPlanner.errors.receiptsClosed'));
    planKey('current');
    receiptUnit.value = { material, unit: unitIndex };
  } catch (failure) {
    error.value = t('physicalPlanner.errors.saveBeforeReceipt', {
      reason: requestMessage(failure),
    });
  }
}
const receiptLifetime = new AbortController();
onBeforeUnmount(() => receiptLifetime.abort());
/** An accepted receipt waits for a running request instead of being dropped by it. */
async function receiptReady() {
  if (receiptLifetime.signal.aborted) throw Error(t('physicalPlanner.errors.viewClosed'));
  if (!busy.value && !props.inactive) return;
  await new Promise<void>((resolve, reject) => {
    const closed = () => {
      stop();
      reject(Error(t('physicalPlanner.errors.viewClosed')));
    };
    const stop = watch([busy, () => props.inactive], () => {
      if (busy.value || props.inactive) return;
      stop();
      receiptLifetime.signal.removeEventListener('abort', closed);
      resolve();
    });
    receiptLifetime.signal.addEventListener('abort', closed, { once: true });
  });
}
function applyReceiptPlan(
  fresh: model.PhysicalPlan | undefined,
  reviewed: model.PhysicalPlan,
  material: number,
  acceptedRevision?: bigint,
) {
  const edited = plan.value;
  if (!fresh || !edited || edited.id !== fresh.id)
    throw Error(t('physicalPlanner.errors.reopenPlan'));
  if (savedCurrent.value) {
    acceptPlan(fresh);
    return;
  }
  const line = edited.materials[material];
  const before = reviewed.materials[material];
  if (
    edited.revision === reviewed.revision &&
    fresh.revision === acceptedRevision &&
    edited.state === PlanState.DRAFT &&
    line &&
    before &&
    model.PhysicalMaterial.equals(line, before)
  ) {
    line.allocations = fresh.materials[material]!.allocations;
    edited.revision = fresh.revision;
  } else receiptDraftConflict.value = true;
}
async function updatedReceipt(
  received: model.PhysicalView,
  reviewed: model.PhysicalPlan,
  material: number,
  kind: 'checked' | 'assigned',
) {
  await receiptReady();
  const applied = await run(() => {
    const edited = plan.value;
    if (!edited || !received.plan || received.plan.id !== edited.id)
      throw Error(t('physicalPlanner.errors.reopenPlan'));
    changed = revision.value !== received.revision;
    acceptRevision(received.revision);
    planItems.value = received.items;
    if (kind !== 'checked' || savedCurrent.value || received.plan.revision !== edited.revision)
      applyReceiptPlan(
        received.plan,
        reviewed,
        material,
        kind === 'assigned' ? received.plan.revision : undefined,
      );
    notice.value = t(
      kind === 'assigned'
        ? 'physicalPlanner.notices.deviceAssigned'
        : 'physicalPlanner.notices.planRefreshed',
    );
  });
  if (!applied) throw Error(t('physicalPlanner.errors.notRefreshed'));
}
async function receivedDevice(
  outcome: model.PhysicalReceiptOutcome,
  reviewed: model.PhysicalPlan,
  received?: model.PhysicalView,
) {
  await receiptReady();
  const applied = await run(async () => {
    const id = plan.value?.id;
    if (!id || outcome.plan?.id !== id) {
      notice.value = t('physicalPlanner.notices.otherPlan');
      return;
    }
    changed = true;
    const response = received ?? (await invoke({ oneofKind: 'load', load: { id, revision: 0n } }));
    acceptRevision(response.revision);
    planItems.value = response.items;
    applyReceiptPlan(response.plan, reviewed, outcome.material, outcome.revision);
    notice.value = t('physicalPlanner.notices.received', { revision: outcome.revision.toString() });
  });
  if (!applied) throw Error(t('physicalPlanner.errors.receivedNotRefreshed'));
}
function advanceReceived(outcome: model.PhysicalReceiptOutcome, sharedReference?: string) {
  // The previous editor clears its recovery reference before mounting the next one.
  const edited = plan.value;
  if (
    !savedCurrent.value ||
    !edited ||
    outcome.plan?.id !== edited.id ||
    !receiptUnit.value ||
    edited.revision !== outcome.revision
  )
    return;
  const { material } = receiptUnit.value;
  const line = edited.materials[material];
  const free = line && firstFreeUnit(line);
  receiptUnit.value = free === undefined ? undefined : { material, unit: free, sharedReference };
}

/* A new step: placing, replacing or wiring. */
type Mode = 'placement' | 'replacement' | 'wiring';
const mode = ref<Mode>(
  props.kind === K.CABLE ? 'wiring' : props.kind === K.RACK ? 'placement' : 'replacement',
);
const modes = computed(() =>
  (['placement', 'replacement'] as const)
    .filter((value) => (value === 'replacement' ? props.kind !== K.CABLE : props.kind === K.RACK))
    .map((value) => ({ value, label: t(`physicalPlanner.editor.${value}`) })),
);

const equipment = ref<model.Item>();
const equipmentVolume = ref<model.PhysicalVolume>();
const manualRegion = ref(false);
const emptyRegion = () => ({
  x: { start: '', length: '' },
  y: { start: '', length: '' },
  z: { start: '', length: '' },
});
const allocation = ref(emptyRegion());
const unit = ref('1');
const side = ref<Face>('front');
const lane = ref<'left' | 'right'>('left');
const envelope = computed(() => view.value.definitions[0]?.volume);
const rackGrid = computed(() => view.value.definitions[0]?.rackGrid);
const unitRules = computed(() =>
  rackGrid.value
    ? rackUnit
    : [
        ...rackUnit,
        (value: string | null) =>
          Number(value) <= LAST_OFFSET || t('physicalPlanner.errors.outsideEnclosure'),
      ],
);
const sides = computed(() =>
  (['front', 'rear'] as const).map((value) => ({
    value,
    label: t(`physicalPlanner.allocation.${value}`),
  })),
);
const lanes = computed(() =>
  (['left', 'right'] as const).map((value) => ({
    value,
    label: t(`physicalPlanner.allocation.${value}`),
  })),
);

let choice = 0;
function forgetEquipment() {
  future.value = undefined;
  equipment.value = undefined;
  equipmentVolume.value = undefined;
  manualRegion.value = false;
  allocation.value = emptyRegion();
  return ++choice;
}
/** The space that a body needs for certain; unknown when any upper bound is. */
function dimensions(fields: model.Item['fields']): model.PhysicalVolume | undefined {
  const upper = (fact: string) => {
    const value = fields.find((field) => field.name === fact)?.value;
    if (value?.oneofKind !== 'equipment' || value.equipment.assertion.oneofKind !== 'quantity')
      return undefined;
    const lengthUm = upperMicrometres(value.equipment.assertion.quantity);
    return lengthUm ? { startUm: 0n, lengthUm } : undefined;
  };
  const [x, y, z] = [upper('width'), upper('height'), upper('depth')];
  return x && y && z ? { x, y, z } : undefined;
}
async function choose(item?: model.Item) {
  const turn = forgetEquipment();
  const target = item?.target;
  if (!target) return;
  await run(async () => {
    const reply = await invoke({
      oneofKind: 'read',
      read: { enclosure: target, occupants: false },
    });
    if (turn !== choice) return;
    equipment.value = item;
    const fields = reply.items.find((candidate) => key(candidate.target) === key(target))?.fields;
    if (fields) equipmentVolume.value = dimensions(fields);
  });
}
async function chooseFuture(requested: model.PhysicalMaterialUnit) {
  const material = plan.value?.materials[requested.material];
  if (!material) return;
  await run(() => {
    forgetEquipment();
    equipmentVolume.value = dimensions(material.specifications);
    future.value = requested;
    mode.value = 'placement';
  });
}

function proposedVolume(): model.PhysicalVolume {
  if (manualRegion.value) {
    const extent = (axis: (typeof AXES)[number]) => ({
      startUm: signedMicrometres(allocation.value[axis].start),
      lengthUm: micrometres(allocation.value[axis].length),
    });
    return { x: extent('x'), y: extent('y'), z: extent('z') };
  }
  const body = equipmentVolume.value;
  const rack = envelope.value;
  if (!body?.x || !body.y || !body.z || !rack?.x || !rack.y || !rack.z)
    throw Error(t('physicalPlanner.errors.dimensions'));
  const far = (outer: model.PhysicalExtent, inner: model.PhysicalExtent) =>
    outer.startUm + outer.lengthUm - inner.lengthUm;
  return {
    x: {
      startUm: lane.value === 'right' ? far(rack.x, body.x) : rack.x.startUm,
      lengthUm: body.x.lengthUm,
    },
    y: rackGrid.value
      ? rackAllocation(rackGrid.value, unit.value, body.y.lengthUm)
      : offsetAllocation(rack.y.startUm, unit.value, body.y.lengthUm),
    z: {
      startUm: side.value === 'rear' ? far(rack.z, body.z) : rack.z.startUm,
      lengthUm: body.z.lengthUm,
    },
  };
}
function addPlacement() {
  if (!equipment.value?.target && !future.value) throw Error(t('physicalPlanner.errors.equipment'));
  const placement = model.PhysicalPlacement.create(
    present({
      item: future.value ? undefined : equipment.value?.target,
      material: future.value,
      enclosure: props.target,
      volume: proposedVolume(),
    }),
  );
  if (
    plan.value?.steps.some(
      ({ action }) =>
        action.oneofKind === 'placement' &&
        placementKey(action.placement) === placementKey(placement),
    )
  )
    throw Error(t('physicalPlanner.errors.duplicate'));
  addStep({ oneofKind: 'placement', placement }, [equipment.value]);
}

const predecessor = ref<string | null>(null);
const removePart = ref(false);
const reseat = ref(false);
const moving = ref(false);
const source = ref<AssetRef>();
const sourceView = ref<model.PhysicalView>();
const occupants = computed(() => sourceView.value?.occupancy ?? view.value.occupancy);
const predecessors = computed(() => [
  { value: null, label: t('physicalPlanner.replacement.unresolved') },
  ...occupants.value.map(({ placement }) => ({
    value: key(placement?.item),
    label: nameOf(placement?.item) ?? t('physicalPlanner.componentUnavailable'),
  })),
]);
const established = () =>
  occupants.value.find(({ placement }) => key(placement?.item) === predecessor.value);

watch(
  moving,
  () => {
    sourceView.value = undefined;
    source.value = undefined;
    predecessor.value = null;
  },
  { flush: 'sync' },
);
watch(removePart, (removed) => {
  if (removed) reseat.value = false;
});
watch(reseat, (same) => {
  if (same) removePart.value = false;
});
watch([moving, reseat, predecessor], ([move, same, part], [wasMoving, wasSame]) => {
  if (props.kind !== K.RACK) return;
  if (move || same)
    void choose((sourceView.value ?? view.value).items.find((item) => key(item.target) === part));
  else if (wasMoving || wasSame) void choose();
});
async function chooseSource(item?: model.Item) {
  source.value = undefined;
  sourceView.value = undefined;
  predecessor.value = null;
  const target = item?.target;
  if (!target) return;
  await run(async () => {
    sourceView.value = await invoke({
      oneofKind: 'read',
      read: { enclosure: target, occupants: true },
    });
    source.value = target;
  });
}
async function sourcePage(after?: string) {
  const enclosure = source.value;
  if (!enclosure) return;
  await run(async () => {
    sourceView.value = await invoke({
      oneofKind: 'read',
      read: present({ enclosure, occupants: true, after }),
    });
    predecessor.value = null;
  });
}
function proposePreviousAllocation() {
  attempt(() => {
    const volume = established()?.placement?.volume;
    if (moving.value || !volume?.x || !volume.y || !volume.z)
      throw Error(t('physicalPlanner.errors.previousAllocation'));
    for (const axis of AXES)
      allocation.value[axis] = {
        start: millimetres(volume[axis]!.startUm),
        length: millimetres(volume[axis]!.lengthUm),
      };
    manualRegion.value = true;
  });
}
function addReplacement() {
  if (moving.value && !source.value) throw Error(t('physicalPlanner.errors.source'));
  const old = established();
  if (moving.value && !old) throw Error(t('physicalPlanner.errors.sourcePart'));
  const incoming =
    moving.value || reseat.value
      ? old?.placement?.item
      : removePart.value
        ? undefined
        : equipment.value?.target;
  if (!old && !incoming) throw Error(t('physicalPlanner.errors.part'));
  if (reseat.value && !old) throw Error(t('physicalPlanner.errors.reseat'));
  const replacement = model.PhysicalReplacement.create(
    present({
      position: props.target,
      previous: old?.placement?.item,
      replacement: incoming,
      sourcePosition: moving.value ? source.value : undefined,
      previousBinding: old?.binding?.relationId,
      previousRevision: old?.binding?.revision,
      volume: props.kind === K.RACK && incoming ? proposedVolume() : undefined,
    }),
  );
  addStep({ oneofKind: 'replacement', replacement }, [
    ...view.value.items,
    ...(sourceView.value?.items ?? []),
    equipment.value,
  ]);
}

const cableEnds = ref<model.PhysicalCableEnd[]>([]);
const endsNext = ref<string>();
const endKey = ref<string | null>(null);
const wiringPort = ref<model.Item>();
const wiringState = ref<'port' | 'loose' | 'unknown'>('port');
const wiringIntent = ref(Intent.PRESERVE);
const endOptions = computed(() =>
  cableEnds.value.map((end) => ({
    value: end.key,
    label: t('physicalPlanner.wiring.endOption', { name: end.name, key: end.key }),
  })),
);
const attachments = computed(() =>
  (['port', 'loose', 'unknown'] as const).map((value) => ({
    value,
    label: t(`physicalPlanner.wiring.attachments.${value}`),
  })),
);
const intents = computed(() =>
  [
    Intent.PRESERVE,
    ...(wiringState.value === 'port' ? [Intent.ADOPT_DESTINATION] : []),
    Intent.CLEAR_DESTINATION,
  ].map((value) => ({ value, label: t(`physicalPlanner.wiring.intents.${Intent[value]}`) })),
);
// Only an attached port can become the intended destination.
watch(wiringState, (state) => {
  if (state !== 'port' && wiringIntent.value === Intent.ADOPT_DESTINATION)
    wiringIntent.value = Intent.PRESERVE;
});

function showEnds(reply: model.PhysicalView) {
  cableEnds.value = reply.cableEnds;
  endsNext.value = reply.next;
}
async function loadEnds(after?: string) {
  showEnds(await invoke(endList(after)));
}
function attachment(): model.PhysicalWiring['after'] {
  if (wiringState.value === 'loose') return { oneofKind: 'loose', loose: {} };
  if (wiringState.value === 'unknown') return { oneofKind: 'unknown', unknown: {} };
  const port = wiringPort.value?.target;
  if (!port) throw Error(t('physicalPlanner.errors.connector'));
  return { oneofKind: 'port', port };
}
function addWiring() {
  const end = cableEnds.value.find((known) => known.key === endKey.value);
  if (!end) return;
  const after = attachment();
  const prior =
    plan.value?.steps.findLastIndex(
      ({ action }) =>
        action.oneofKind === 'wiring' &&
        key(action.wiring.cable) === key(props.target) &&
        action.wiring.endKey === end.key,
    ) ?? -1;
  const wiring = model.PhysicalWiring.create({
    cable: props.target,
    endKey: end.key,
    intent: wiringIntent.value,
    after,
    basis:
      prior === -1
        ? { oneofKind: 'expectedEndRevision', expectedEndRevision: end.revision }
        : { oneofKind: 'afterStep', afterStep: prior },
  });
  addStep({ oneofKind: 'wiring', wiring }, [
    after.oneofKind === 'port' ? wiringPort.value : undefined,
  ]);
}

const ADD: Record<Mode, () => void> = {
  placement: addPlacement,
  replacement: addReplacement,
  wiring: addWiring,
};
const add = () => attempt(ADD[mode.value]);
const incomplete = computed(
  () =>
    mode.value === 'placement' &&
    ((!equipment.value?.target && !future.value) ||
      (!manualRegion.value && !equipmentVolume.value)),
);
const placeable = computed(
  () =>
    mode.value === 'placement' ||
    (mode.value === 'replacement' && props.kind === K.RACK && !removePart.value),
);

/* Pointer and keyboard on the drawing choose the same coordinates as the fields. */
const chosenKey = () =>
  future.value
    ? placementKey(model.PhysicalPlacement.create({ material: future.value }))
    : key(equipment.value?.target);
function dragEquipment(event: DragEvent) {
  if (!event.dataTransfer || !(equipment.value?.target || future.value)) return;
  event.dataTransfer.effectAllowed = 'copy';
  event.dataTransfer.setData('application/x-omloom-equipment', chosenKey());
}
function unitAt(y: number, top: number) {
  const height = equipmentVolume.value?.y?.lengthUm;
  if (rackGrid.value && envelope.value?.y && height !== undefined) {
    const chosen = rackUnitAt(
      rackGrid.value,
      envelope.value.y.startUm + BigInt(Math.round(y * 1000)),
      height,
    );
    if (chosen === undefined) throw Error(t('physicalPlanner.errors.outsideGrid'));
    return chosen;
  }
  const offset = Math.floor((y - top) / UNIT_MM) + 1;
  if (offset < 1 || offset > LAST_OFFSET) throw Error(t('physicalPlanner.errors.outsideEnclosure'));
  return String(offset);
}
function dropEquipment({ equipment: dragged, x, y, width, top }: Drop) {
  if (!editable.value || manualRegion.value || !equipmentVolume.value || dragged !== chosenKey())
    return;
  attempt(() => {
    unit.value = unitAt(y, top);
    const fromFront = side.value === 'front' ? x : width - x;
    lane.value = fromFront < width / 2 ? 'left' : 'right';
    if (mode.value !== 'wiring') ADD[mode.value]();
  });
}
function neighbour(up: boolean) {
  if (rackGrid.value) {
    const height = equipmentVolume.value?.y?.lengthUm;
    if (height === undefined) throw Error(t('physicalPlanner.errors.unknownHeight'));
    return adjacentRackUnit(rackGrid.value, unit.value, height, up);
  }
  const offset = Number(unit.value);
  return Number.isFinite(offset)
    ? String(Math.min(LAST_OFFSET, Math.max(1, offset + (up ? -1 : 1))))
    : unit.value;
}
function navigate(event: KeyboardEvent) {
  if (
    !editable.value ||
    manualRegion.value ||
    !['Enter', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'].includes(event.key)
  )
    return;
  event.preventDefault();
  if (event.key === 'Enter') {
    if (mode.value !== 'wiring') add();
  } else if (event.key === 'ArrowUp' || event.key === 'ArrowDown') {
    attempt(() => {
      unit.value = neighbour(event.key === 'ArrowUp');
    });
  } else lane.value = (event.key === 'ArrowLeft') === (side.value === 'front') ? 'left' : 'right';
}
/** Proposals of this plan for this enclosure that nobody has reported yet. */
const proposals = computed(() =>
  (plan.value?.steps ?? []).flatMap(({ action, state }) => {
    if (!outstanding(state)) return [];
    if (action.oneofKind === 'placement')
      return key(action.placement.enclosure) === key(props.target) ? [action.placement] : [];
    if (
      action.oneofKind !== 'replacement' ||
      !action.replacement.volume ||
      key(action.replacement.position) !== key(props.target)
    )
      return [];
    const { replacement: item, position: enclosure, volume } = action.replacement;
    return [model.PhysicalPlacement.create(present({ item, enclosure, volume }))];
  }),
);

/* Reservation and the report of work done. */
const deadline = ref('');
const discrepancy = ref('');
const actualReport = ref(false);
const performed = ref<number[]>([]);
const notPerformed = ref<number[]>([]);
function resetReport() {
  actualReport.value = false;
  performed.value = [];
  notPerformed.value = [];
  discrepancy.value = '';
}
watch(
  () => plan.value?.id,
  () => {
    hypotheses.value.clear();
    receiptUnit.value = undefined;
    future.value = undefined;
    performed.value = [];
    notPerformed.value = [];
  },
  { flush: 'sync' },
);
async function reserve() {
  await run(async () => {
    acceptPlan(
      (
        await invoke({
          oneofKind: 'reserve',
          reserve: { plan: planKey('current'), untilMs: BigInt(Date.parse(deadline.value)) },
        })
      ).plan,
    );
    notice.value = t('physicalPlanner.notices.reserved');
    await summaries();
  });
}
async function complete() {
  await run(async () => {
    if (!performed.value.length && !notPerformed.value.length)
      throw Error(t('physicalPlanner.errors.outcomes'));
    const completion = model.PhysicalCompletion.create(
      present({
        plan: planKey('current'),
        completedSteps: performed.value,
        notPerformedSteps: notPerformed.value,
        actualState: actualReport.value,
        discrepancy: discrepancy.value || undefined,
      }),
    );
    acceptPlan((await invoke({ oneofKind: 'complete', complete: completion })).plan);
    performed.value = [];
    notPerformed.value = [];
    notice.value = t('physicalPlanner.notices.reported');
    await refresh();
    await summaries();
  });
}
async function recheck() {
  await run(async () => {
    await refresh();
    acceptPlan(
      (
        await invoke({
          oneofKind: 'complete',
          complete: model.PhysicalCompletion.create({ plan: planKey('current') }),
        })
      ).plan,
    );
    notice.value = t('physicalPlanner.notices.rechecked');
  });
}
async function cancel() {
  await run(async () => {
    acceptPlan((await invoke({ oneofKind: 'cancel', cancel: planKey('stop') })).plan);
    notice.value = t('physicalPlanner.notices.stopped');
    await summaries();
  });
}
</script>

<template>
  <q-card flat bordered class="physical-planner q-my-md" :inert="inactive">
    <q-expansion-item v-model="expanded" :label="$t('physicalPlanner.title')">
      <div class="q-pa-md q-gutter-y-md text-break">
        <p class="text-grey-8">{{ $t('physicalPlanner.hint') }}</p>
        <p v-if="status" role="status">{{ status }}</p>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <p v-if="assessment" class="text-grey-8">
          {{
            $t('physicalPlanner.assessment.checked', { revision: assessment.revision.toString() })
          }}
        </p>
        <div v-if="busy && !loaded" :aria-label="$t('physicalPlanner.loading')">
          <q-skeleton type="text" width="30%" />
          <q-skeleton v-for="row in 2" :key="row" type="QToolbar" class="q-mb-sm" />
          <q-skeleton type="rect" height="240px" />
        </div>
        <template v-if="loaded">
          <section class="q-gutter-y-sm" :aria-label="$t('physicalPlanner.plans.region')">
            <h3 class="text-subtitle1 text-weight-medium q-my-none">
              {{ $t('physicalPlanner.plans.title') }}
            </h3>
            <q-list
              v-if="plans.length"
              tag="ul"
              bordered
              separator
              class="rounded-borders q-pa-none q-mb-none"
            >
              <q-item
                v-for="saved in plans"
                :key="saved.id"
                tag="li"
                class="q-pa-none"
                :active="saved.id === plan?.id"
              >
                <q-btn
                  flat
                  no-caps
                  align="left"
                  color="primary"
                  class="full-width"
                  :disable="busy"
                  :label="
                    $t('physicalPlanner.plans.item', {
                      name: saved.name,
                      state: words(PlanState, saved.state),
                    })
                  "
                  @click="load(saved)"
                />
              </q-item>
            </q-list>
            <div class="row q-gutter-sm">
              <q-btn
                v-bind="button"
                outline
                :disable="busy"
                :label="$t('physicalPlanner.plans.create')"
                @click="newPlan"
              />
              <q-btn
                v-bind="button"
                flat
                :disable="busy"
                :label="$t('physicalPlanner.plans.first')"
                @click="run(() => summaries())"
              />
              <q-btn
                v-if="nextPlans"
                v-bind="button"
                flat
                :disable="busy"
                :label="$t('physicalPlanner.plans.next')"
                @click="run(() => summaries(nextPlans))"
              />
            </div>
          </section>

          <!-- When both do not fit side by side, the editor comes first. -->
          <div class="plan-layout row reverse-wrap items-end">
            <PhysicalElevation
              v-model:side="side"
              class="plan-elevation"
              :view="view"
              :planned="proposals"
              :title="placementTitle"
              :busy="busy"
              @page="run(() => refresh(false, $event))"
              @dropped="dropEquipment"
              @navigate="navigate"
            >
              <template v-if="editable && placeable && equipmentVolume && !manualRegion" #draggable>
                <q-btn
                  v-bind="button"
                  outline
                  icon="drag_indicator"
                  draggable="true"
                  :disable="busy"
                  :label="$t('physicalPlanner.allocation.drag')"
                  @dragstart="dragEquipment"
                  @click="add"
                />
              </template>
            </PhysicalElevation>
            <section
              class="plan-editor q-gutter-y-md"
              :aria-label="$t('physicalPlanner.editor.region')"
            >
              <q-banner
                v-if="receiptDraftConflict"
                role="alert"
                rounded
                class="bg-warning text-dark"
                >{{ $t('physicalPlanner.editor.receiptConflict') }}</q-banner
              >
              <PhysicalMaterials
                :materials="plan?.materials ?? NO_MATERIALS"
                :uses="materialUses"
                :items="planItems"
                :working="current"
                :editable="editable"
                :receivable="receivable"
                :can-place="kind === K.RACK"
                :busy="busy"
                @update="updateMaterials"
                @receive="receiveMaterial"
                @create="startReceipt"
                @selected="rememberItem"
                @place="chooseFuture"
                @remove="removeMaterial"
              />
              <ReceivedDevice
                v-if="receiptUnit && plan?.materials[receiptUnit.material]"
                :key="`${plan.id}/${receiptUnit.material}/${receiptUnit.unit}`"
                :plan="plan"
                :material="receiptUnit.material"
                :unit="receiptUnit.unit"
                :shared-reference="receiptUnit.sharedReference"
                :working="current"
                :definitions="definitions"
                :inactive="busy || inactive"
                :recorded="receivedDevice"
                :updated="updatedReceipt"
                @advance="advanceReceived"
                @inventory-changed="emit('changed')"
                @open="openReceived"
                @close="receiptUnit = undefined"
              />

              <template v-if="editable">
                <q-form
                  class="q-gutter-y-md"
                  :aria-label="$t('physicalPlanner.editor.step')"
                  @submit="add"
                >
                  <q-btn-toggle
                    v-if="modes.length > 1"
                    v-model="mode"
                    spread
                    rounded
                    unelevated
                    no-caps
                    color="white"
                    text-color="primary"
                    toggle-color="primary"
                    class="plan-toggle"
                    :disable="busy"
                    :options="modes"
                  />
                  <q-btn
                    v-for="only in modes.length === 1 ? modes : []"
                    :key="only.value"
                    v-bind="button"
                    outline
                    :disable="busy"
                    :aria-pressed="mode === only.value"
                    :label="only.label"
                    @click="mode = only.value"
                  />

                  <PlacementSearch
                    v-if="mode === 'placement'"
                    kind="equipment"
                    :roots="current.roots"
                    :disable="busy"
                    @select="choose"
                  />
                  <template v-else-if="mode === 'replacement'">
                    <q-checkbox
                      v-model="moving"
                      :disable="busy"
                      :label="$t('physicalPlanner.replacement.moving')"
                    />
                    <PlacementSearch
                      v-if="moving"
                      kind="enclosure"
                      :roots="current.roots"
                      :disable="busy"
                      @select="chooseSource"
                    />
                    <div v-if="moving && source" class="row q-gutter-sm">
                      <q-btn
                        v-bind="button"
                        outline
                        :disable="busy"
                        :label="$t('physicalPlanner.replacement.firstSource')"
                        @click="sourcePage()"
                      />
                      <q-btn
                        v-if="sourceView?.next"
                        v-bind="button"
                        outline
                        :disable="busy"
                        :label="$t('physicalPlanner.replacement.nextSource')"
                        @click="sourcePage(sourceView.next)"
                      />
                    </div>
                    <q-select
                      v-model="predecessor"
                      v-bind="selection"
                      :disable="busy"
                      :options="predecessors"
                      :label="$t('physicalPlanner.replacement.predecessor')"
                    />
                    <template v-if="!moving">
                      <div class="column items-start">
                        <q-checkbox
                          v-model="removePart"
                          :disable="busy"
                          :label="$t('physicalPlanner.replacement.remove')"
                        />
                        <q-checkbox
                          v-model="reseat"
                          :disable="busy"
                          :label="$t('physicalPlanner.replacement.reseat')"
                        />
                      </div>
                      <PlacementSearch
                        v-if="!removePart && !reseat"
                        :kind="kind === K.PHYSICAL_POSITION ? 'component' : 'equipment'"
                        :roots="current.roots"
                        :disable="busy"
                        @select="choose"
                      />
                    </template>
                    <p class="text-grey-8">{{ $t('physicalPlanner.replacement.hint') }}</p>
                  </template>
                  <template v-else>
                    <p class="text-grey-8">{{ $t('physicalPlanner.wiring.hint') }}</p>
                    <q-select
                      v-model="endKey"
                      v-bind="selection"
                      :disable="busy"
                      :options="endOptions"
                      :label="$t('physicalPlanner.wiring.end')"
                      :rules="required"
                    />
                    <q-btn
                      v-if="endsNext"
                      v-bind="button"
                      outline
                      :disable="busy"
                      :label="$t('physicalPlanner.wiring.nextEnds')"
                      @click="run(() => loadEnds(endsNext))"
                    />
                    <q-select
                      v-model="wiringState"
                      v-bind="selection"
                      :disable="busy"
                      :options="attachments"
                      :label="$t('physicalPlanner.wiring.attachment')"
                    />
                    <PlacementSearch
                      v-if="wiringState === 'port'"
                      kind="port"
                      :roots="current.roots"
                      :disable="busy"
                      @select="wiringPort = $event"
                    />
                    <q-select
                      v-model="wiringIntent"
                      v-bind="selection"
                      :disable="busy"
                      :options="intents"
                      :label="$t('physicalPlanner.wiring.intent')"
                    />
                  </template>

                  <template v-if="placeable">
                    <p v-if="equipment">
                      {{
                        $t('physicalPlanner.allocation.selected', {
                          name: input(equipment.fields.find((field) => field.name === 'name')),
                        })
                      }}
                      {{
                        $t(
                          equipmentVolume
                            ? 'physicalPlanner.allocation.known'
                            : 'physicalPlanner.allocation.unknown',
                        )
                      }}
                    </p>
                    <p v-if="future && plan?.materials[future.material]">
                      {{
                        $t('physicalPlanner.allocation.future', {
                          name: plan.materials[future.material]!.name,
                          unit: future.unit + 1,
                        })
                      }}
                      {{
                        $t(
                          equipmentVolume
                            ? 'physicalPlanner.allocation.futureKnown'
                            : 'physicalPlanner.allocation.futureUnknown',
                        )
                      }}
                    </p>
                    <q-btn
                      v-if="mode === 'replacement' && !moving && predecessor"
                      v-bind="button"
                      outline
                      :disable="busy"
                      :label="$t('physicalPlanner.replacement.reuse')"
                      @click="proposePreviousAllocation"
                    />
                    <div v-if="equipment || future">
                      <q-checkbox
                        v-model="manualRegion"
                        :disable="busy"
                        :label="$t('physicalPlanner.allocation.explicit')"
                      />
                    </div>
                    <template v-if="manualRegion">
                      <p class="text-grey-8">{{ $t('physicalPlanner.allocation.hint') }}</p>
                      <div v-for="axis in AXES" :key="axis" class="row q-col-gutter-sm">
                        <q-input
                          v-model="allocation[axis].start"
                          v-bind="control"
                          class="col-12 col-sm"
                          inputmode="decimal"
                          maxlength="21"
                          :disable="busy"
                          :label="
                            $t('physicalPlanner.allocation.start', { axis: axis.toUpperCase() })
                          "
                          :rules="coordinate"
                        />
                        <q-input
                          v-model="allocation[axis].length"
                          v-bind="control"
                          class="col-12 col-sm"
                          inputmode="decimal"
                          maxlength="20"
                          :disable="busy"
                          :label="
                            $t('physicalPlanner.allocation.length', { axis: axis.toUpperCase() })
                          "
                          :rules="length"
                        />
                      </div>
                    </template>
                    <template v-else>
                      <p class="text-grey-8">
                        {{
                          $t(
                            rackGrid
                              ? 'physicalPlanner.allocation.grid'
                              : 'physicalPlanner.allocation.noGrid',
                          )
                        }}
                      </p>
                      <q-input
                        v-model="unit"
                        v-bind="control"
                        inputmode="decimal"
                        maxlength="12"
                        :disable="busy"
                        :label="
                          $t(
                            rackGrid
                              ? 'physicalPlanner.allocation.unit'
                              : 'physicalPlanner.allocation.offset',
                          )
                        "
                        :rules="unitRules"
                      />
                      <q-select
                        v-model="side"
                        v-bind="selection"
                        :disable="busy"
                        :options="sides"
                        :label="$t('physicalPlanner.allocation.side')"
                      />
                      <q-select
                        v-model="lane"
                        v-bind="selection"
                        :disable="busy"
                        :options="lanes"
                        :label="$t('physicalPlanner.allocation.lane')"
                      />
                    </template>
                  </template>
                  <q-btn
                    v-bind="button"
                    type="submit"
                    outline
                    :disable="busy || incomplete"
                    :label="
                      $t(
                        mode === 'placement'
                          ? 'physicalPlanner.allocation.add'
                          : `physicalPlanner.${mode}.add`,
                      )
                    "
                  />
                </q-form>

                <q-form :key="planForm" class="q-gutter-y-sm" @submit="save">
                  <q-input
                    v-model="name"
                    v-bind="control"
                    maxlength="160"
                    :disable="busy"
                    :label="$t('physicalPlanner.editor.name')"
                    :rules="required"
                  />
                  <div class="row q-gutter-sm">
                    <q-btn
                      v-bind="button"
                      outline
                      :disable="busy || !plan?.steps.length"
                      :label="$t('physicalPlanner.editor.check')"
                      @click="preview"
                    />
                    <q-btn
                      v-bind="button"
                      type="submit"
                      unelevated
                      :disable="busy || !plan || (!plan.steps.length && !plan.materials.length)"
                      :label="$t('physicalPlanner.editor.save')"
                    />
                  </div>
                </q-form>
              </template>

              <template v-if="plan">
                <h3 class="text-subtitle1 text-weight-medium q-my-none">
                  {{ plan.name || name }}
                  <small class="text-grey-8">{{ words(PlanState, plan.state) }}</small>
                </h3>
                <PlanBill
                  :plan="plan"
                  :items="planItems"
                  :name="nameOf"
                  :busy="busy"
                  @export="exportPlan"
                />
                <PlannedSteps
                  v-model:performed="performed"
                  v-model:not-performed="notPerformed"
                  :plan="plan"
                  :items="planItems"
                  :hypotheses="hypotheses"
                  :working="current"
                  :name="nameOf"
                  :title="placementTitle"
                  :busy="busy"
                  :saved="savedCurrent"
                  :editable="editable"
                  :receivable="receivable"
                  :installable="installable"
                  :actual="actualReport"
                  @receive="startReceipt($event.material, $event.unit)"
                  @remove="removeStep"
                  @selected="rememberItem"
                  @control="updateControl"
                  @review="reviewReplacement"
                  @endpoints="
                    (replacement, pairs) => {
                      replacement.endpoints = pairs;
                    }
                  "
                />
                <q-btn
                  v-if="plan.state === PlanState.PARTIAL"
                  v-bind="button"
                  outline
                  :disable="busy"
                  :label="$t('physicalPlanner.outcome.recheck')"
                  @click="recheck"
                />
                <div v-if="plan.state !== PlanState.COMPLETED">
                  <q-checkbox
                    v-model="actualReport"
                    :label="$t('physicalPlanner.outcome.actual')"
                  />
                </div>
                <p v-if="plan.id && !savedCurrent">{{ $t('physicalPlanner.errors.saveDraft') }}</p>
                <q-form
                  v-if="plan.state === PlanState.DRAFT"
                  class="q-gutter-y-sm"
                  @submit="reserve"
                >
                  <q-input
                    v-model="deadline"
                    v-bind="control"
                    stack-label
                    type="datetime-local"
                    :label="$t('physicalPlanner.outcome.until')"
                    :rules="inFuture"
                  />
                  <q-btn
                    v-bind="button"
                    type="submit"
                    outline
                    :disable="busy || !savedCurrent"
                    :label="$t('physicalPlanner.outcome.reserve')"
                  />
                </q-form>
                <q-form v-if="installable" class="q-gutter-y-sm" @submit="complete">
                  <q-input
                    v-model="discrepancy"
                    v-bind="control"
                    type="textarea"
                    maxlength="2048"
                    :label="$t('physicalPlanner.outcome.discrepancies')"
                  />
                  <p class="text-grey-8">{{ $t('physicalPlanner.outcome.hint') }}</p>
                  <q-btn
                    v-bind="button"
                    type="submit"
                    unelevated
                    :disable="busy || !savedCurrent || (!performed.length && !notPerformed.length)"
                    :label="$t('physicalPlanner.outcome.record')"
                  />
                </q-form>
                <q-btn
                  v-if="stoppable"
                  flat
                  rounded
                  no-caps
                  color="negative"
                  :disable="busy"
                  :label="$t('physicalPlanner.outcome.stop')"
                  @click="cancel"
                />
              </template>
              <ReplacementQuality
                :buckets="quality"
                :next="qualityNext"
                :disabled="busy"
                @load="loadQuality"
              />
            </section>
          </div>
        </template>
      </div>
    </q-expansion-item>
  </q-card>
</template>

<style scoped lang="scss">
.physical-planner :deep(.plan-toggle) {
  border: 1px solid $primary;
}
.plan-layout {
  gap: 24px;
}
.plan-elevation {
  flex: 1 1 260px;
  min-width: 0;
}
.plan-editor {
  flex: 2 1 420px;
  min-width: 0;
}
</style>
