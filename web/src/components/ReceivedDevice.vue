<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import AssetEditor from './AssetEditor.vue';
import PlacementSearch from './PlacementSearch.vue';
import { AssetKind, call, model, requestMessage, type AssetRef, type Field } from './api';
import {
  claimReceiptReference,
  clearReceiptReference,
  matchesReceipt,
  readReceiptReferences,
  type ReceiptReference,
} from './receipt-reference';
import { provenNotCommitted } from '@/services/mutation-outcome';
import { present } from '@/services/present';

const props = defineProps<{
  plan: model.PhysicalPlan;
  material: number;
  unit: number;
  working: model.WorkingContext;
  definitions: model.Definition[];
  sharedReference?: string | undefined;
  inactive?: boolean;
  recorded: (
    outcome: model.PhysicalReceiptOutcome,
    reviewed: model.PhysicalPlan,
    view?: model.PhysicalView,
  ) => Promise<void>;
  updated: (
    view: model.PhysicalView,
    reviewed: model.PhysicalPlan,
    material: number,
    kind: 'checked' | 'assigned',
  ) => Promise<void>;
}>();
const emit = defineEmits<{
  inventoryChanged: [];
  close: [];
  open: [item: AssetRef];
  advance: [outcome: model.PhysicalReceiptOutcome, sharedReference?: string];
}>();
const { t } = useI18n();

const MAX_FIELDS = 32;
const MAX_REFERENCE_BYTES = 160;
const RECEIVABLE = [
  model.PhysicalPlanState.DRAFT,
  model.PhysicalPlanState.RESERVED,
  model.PhysicalPlanState.PARTIAL,
];
const primary = { unelevated: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };

const reviewedPlan = shallowRef(model.PhysicalPlan.clone(props.plan));
const explanation = ref(props.sharedReference ?? '');
const shareReference = ref(props.sharedReference !== undefined);
const error = ref('');
const pending = ref(true);
const recovered = ref<model.PhysicalReceiptOutcome>();
const unavailable = shallowRef<ReceiptReference>();
const recoveryPlan = shallowRef<model.PhysicalPlan>();
const recoveryRevision = ref<bigint>();
const showExisting = ref(false);
const existing = shallowRef<model.Item>();
const inventory = model.WorkingContext.create();
const editor = ref<InstanceType<typeof AssetEditor>>();
const reviewing = ref(false);
const recovering = ref(false);
const rejected = ref(false);
const inventoryOnly = ref(false);
const inventoryCreated = ref<AssetRef>();
const touched = ref(false);

const scope = () => ({ plan: reviewedPlan.value.id!, material: props.material, unit: props.unit });
const completed = computed(() => {
  const outcome = recovered.value;
  return outcome?.plan?.id === reviewedPlan.value.id &&
    outcome?.material === props.material &&
    outcome.unit === props.unit
    ? outcome
    : undefined;
});
const refused = computed(
  () => rejected.value && !pending.value && !inventoryOnly.value && !completed.value,
);

async function checkReference() {
  try {
    const saved = await readReceiptReferences(scope().plan);
    const prior = saved.find((value) => matchesReceipt(value, scope())) ?? saved[0];
    pending.value = prior !== undefined && matchesReceipt(prior, scope());
    // Another unit may still be saving. Inspect its accepted result without fencing it.
    if (prior) await recover(prior, matchesReceipt(prior, scope()));
  } catch (e) {
    error.value = requestMessage(e);
  }
}
onMounted(() => void checkReference());

async function review() {
  if (pending.value || reviewing.value) return;
  reviewing.value = true;
  error.value = '';
  try {
    const response = await call(
      {
        oneofKind: 'physical',
        physical: {
          action: { oneofKind: 'load', load: { id: reviewedPlan.value.id!, revision: 0n } },
        },
      },
      model.WorkingContext.create(present({ ...props.working, expected: undefined })),
    );
    if (response.oneofKind !== 'physical' || !response.physical.plan)
      throw Error(t('receivedDevice.errors.plan'));
    const current = response.physical.plan;
    const line = current.materials[props.material];
    if (
      !RECEIVABLE.includes(current.state) ||
      line?.kind !== AssetKind.DEVICE ||
      props.unit >= line.quantity ||
      line.allocations.some((a) => a.unit === props.unit)
    )
      throw Error(t('receivedDevice.errors.unit'));
    if (!(await editor.value?.reprepareCreation()))
      throw Error(t('receivedDevice.errors.creation'));
    reviewedPlan.value = current;
    rejected.value = false;
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    reviewing.value = false;
  }
}

function warnDraft(event: BeforeUnloadEvent) {
  if (touched.value && !pending.value && !completed.value && !inventoryCreated.value)
    event.preventDefault();
}
window.addEventListener('beforeunload', warnDraft);
onBeforeUnmount(() => window.removeEventListener('beforeunload', warnDraft));

async function recover(reference?: ReceiptReference, resolveAdmission = true) {
  if (recovering.value) return;
  recovering.value = true;
  error.value = '';
  try {
    const saved =
      reference ??
      (await readReceiptReferences(scope().plan)).find((value) => matchesReceipt(value, scope()));
    if (!saved) {
      if (recovered.value) await props.recorded(recovered.value, reviewedPlan.value);
      pending.value = false;
      return;
    }
    const lookup = { revision: BigInt(saved.revision), plan: saved.plan };
    const action: model.Physical['action'] = resolveAdmission
      ? { oneofKind: 'recoverReceipt', recoverReceipt: lookup }
      : { oneofKind: 'receiptOutcome', receiptOutcome: lookup };
    const response = await call(
      { oneofKind: 'physical', physical: { action } },
      model.WorkingContext.create(),
    );
    if (response.oneofKind !== 'physical') throw Error(t('receivedDevice.errors.check'));
    const view = response.physical;
    if (view.receipt && (saved.material === undefined || saved.unit === undefined))
      throw Error(t('receivedDevice.errors.incomplete'));
    if (
      view.receipt &&
      view.receipt.material === saved.material &&
      view.receipt.unit === saved.unit
    ) {
      recovered.value = view.receipt;
      await props.recorded(view.receipt, reviewedPlan.value, view.plan ? view : undefined);
      await clearReceiptReference(saved);
      pending.value = false;
    } else if (
      view.receipt ||
      view.receiptRecovery === model.PhysicalReceiptRecovery.NOT_COMMITTED
    ) {
      // A different unit committed at this revision, so this attempt cannot commit.
      if (view.plan)
        await props.updated(view, reviewedPlan.value, saved.material ?? props.material, 'checked');
      await clearReceiptReference(saved);
      pending.value = false;
      if (matchesReceipt(saved, scope())) {
        rejected.value = true;
        error.value = t('receivedDevice.errors.notSaved');
      }
    } else if (view.receiptRecovery === model.PhysicalReceiptRecovery.UNAVAILABLE) {
      await props.updated(view, reviewedPlan.value, saved.material ?? props.material, 'checked');
      unavailable.value = saved;
      recoveryPlan.value = view.plan;
      recoveryRevision.value = view.revision;
      pending.value = matchesReceipt(saved, scope());
    } else throw Error(t('receivedDevice.errors.result'));
  } catch (e) {
    // Opportunistic checks of another unit leave its reference intact and do not
    // turn a missing result into an error on this unit's form.
    if (!reference || matchesReceipt(reference, scope()))
      error.value = t('receivedDevice.errors.unresolved', { reason: requestMessage(e) });
  } finally {
    recovering.value = false;
  }
}

async function findExisting() {
  if (!unavailable.value) return;
  await recover(unavailable.value);
  if (unavailable.value) showExisting.value = true;
}
async function useExisting() {
  const saved = unavailable.value;
  const target = existing.value?.target;
  const plan = recoveryPlan.value;
  if (
    saved?.material === undefined ||
    saved.unit === undefined ||
    !target ||
    !plan?.id ||
    recoveryRevision.value === undefined
  )
    return;
  recovering.value = true;
  error.value = '';
  try {
    const working = model.WorkingContext.create({
      ...props.working,
      expected: recoveryRevision.value,
    });
    const allocation = {
      unit: saved.unit,
      item: target,
      basis: t('receivedDevice.unavailable.basis'),
    };
    const response = await call(
      {
        oneofKind: 'physical',
        physical: {
          action: {
            oneofKind: 'receive',
            receive: {
              plan: { id: plan.id, revision: plan.revision },
              material: saved.material,
              allocation,
            },
          },
        },
      },
      working,
    );
    if (response.oneofKind !== 'physical') throw Error(t('receivedDevice.errors.assign'));
    await props.updated(response.physical, plan, saved.material, 'assigned');
    await clearReceiptReference(saved);
    unavailable.value = undefined;
    pending.value = false;
    showExisting.value = false;
    if (matchesReceipt(saved, scope())) inventoryCreated.value = target;
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    recovering.value = false;
  }
}

async function submit(changes: Field[], creation: model.WorkingContext, next: boolean) {
  if (!reviewedPlan.value.id || creation.expected === undefined)
    throw Error(t('receivedDevice.errors.unsaved'));
  if (changes.length > MAX_FIELDS)
    throw Error(t('receivedDevice.errors.fields', { max: MAX_FIELDS }));
  if (
    new TextEncoder().encode(explanation.value).length > MAX_REFERENCE_BYTES ||
    /\p{Cc}/u.test(explanation.value)
  )
    throw Error(t('receivedDevice.errors.reference', { max: MAX_REFERENCE_BYTES }));
  // Store only a non-authorizing lookup reference before the request can leave this tab.
  const saved = await claimReceiptReference({ ...scope(), revision: String(creation.expected) });
  if (!saved) {
    pending.value = true;
    await recover(undefined, false);
    throw Error(t('receivedDevice.errors.earlier'));
  }
  pending.value = true;
  const working = model.WorkingContext.create({ ...props.working, expected: creation.expected });
  try {
    const receiveDevice = present({
      plan: { id: reviewedPlan.value.id, revision: reviewedPlan.value.revision },
      material: props.material,
      unit: props.unit,
      inventory: model.WorkingContext.create(present({ ...creation, expected: undefined })),
      changes,
      explanation: explanation.value.trim() ? explanation.value : undefined,
    });
    const response = await call(
      {
        oneofKind: 'physical',
        physical: { action: { oneofKind: 'receiveDevice', receiveDevice } },
      },
      working,
    );
    if (response.oneofKind !== 'physical' || !response.physical.receipt)
      throw Error(t('receivedDevice.errors.response'));
    recovered.value = response.physical.receipt;
    await props.recorded(response.physical.receipt, reviewedPlan.value);
    await clearReceiptReference(saved);
    pending.value = false;
    if (next)
      emit(
        'advance',
        response.physical.receipt,
        shareReference.value ? explanation.value : undefined,
      );
  } catch (e) {
    if (provenNotCommitted(e)) {
      await clearReceiptReference(saved);
      pending.value = false;
      rejected.value = true;
      error.value = t('receivedDevice.errors.rejected');
    } else await recover(saved);
    throw e;
  }
}

function createInventoryOnly() {
  inventoryOnly.value = true;
  error.value = '';
}
function openCard() {
  const item = recovered.value?.item ?? inventoryCreated.value;
  if (item) emit('open', item);
}
function inventorySaved(target: AssetRef | undefined) {
  if (!target) return;
  inventoryCreated.value = target;
  emit('inventoryChanged');
}
</script>

<template>
  <q-card
    tag="section"
    flat
    bordered
    class="received-device q-my-md"
    :aria-label="$t('receivedDevice.title')"
    @input="touched = true"
  >
    <q-card-section class="q-gutter-y-md">
      <h4 class="text-subtitle1 text-weight-medium">
        {{ $t(inventoryOnly ? 'receivedDevice.inventoryTitle' : 'receivedDevice.title') }}
      </h4>
      <p v-if="completed">
        {{
          $t('receivedDevice.original', {
            material: completed.material + 1,
            unit: completed.unit + 1,
          })
        }}
      </p>
      <template v-else>
        <p class="text-break">
          {{
            $t('receivedDevice.subject', {
              plan: reviewedPlan.name,
              material: reviewedPlan.materials[material]?.name,
              unit: unit + 1,
            })
          }}
        </p>
        <p v-if="!inventoryOnly" class="text-grey-8">{{ $t('receivedDevice.hint') }}</p>
        <p v-if="recovered" role="status">
          {{
            $t('receivedDevice.earlier', {
              material: recovered.material + 1,
              unit: recovered.unit + 1,
              current: unit + 1,
            })
          }}
        </p>
      </template>

      <template v-if="unavailable">
        <p role="status">
          {{
            unavailable.unit === undefined
              ? $t('receivedDevice.unavailable.unknown')
              : $t('receivedDevice.unavailable.unit', { unit: unavailable.unit + 1 })
          }}
        </p>
        <div>
          <q-btn
            v-bind="secondary"
            :disable="recovering || unavailable.material === undefined"
            :label="$t('receivedDevice.unavailable.find')"
            @click="findExisting"
          />
        </div>
        <template v-if="showExisting">
          <PlacementSearch
            kind="material"
            :roots="[]"
            :allowed-kinds="[AssetKind.DEVICE]"
            @select="existing = $event"
          />
          <div>
            <q-btn
              v-bind="primary"
              :disable="!existing || recovering"
              :label="$t('receivedDevice.unavailable.use')"
              @click="useExisting"
            />
          </div>
        </template>
      </template>

      <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
        error
      }}</q-banner>
      <div v-if="refused" class="row q-gutter-sm">
        <q-btn
          v-bind="secondary"
          :loading="reviewing"
          :label="$t('receivedDevice.review')"
          @click="review"
        />
        <q-btn
          v-bind="inline"
          :disable="reviewing"
          :label="$t('receivedDevice.inventory.start')"
          @click="createInventoryOnly"
        />
      </div>

      <template v-if="pending">
        <p role="status">
          {{
            $t(completed ? 'receivedDevice.pending.accepted' : 'receivedDevice.pending.checking')
          }}
        </p>
        <div class="row q-gutter-sm">
          <q-btn
            v-bind="secondary"
            :disable="recovering"
            :label="$t('receivedDevice.pending.recover')"
            @click="recover()"
          />
          <q-btn
            v-bind="inline"
            :label="$t('receivedDevice.pending.close')"
            @click="emit('close')"
          />
        </div>
      </template>
      <template v-else-if="completed">
        <p role="status">
          {{ $t('receivedDevice.accepted.status', { revision: completed.revision.toString() }) }}
        </p>
        <div class="row q-gutter-sm">
          <q-btn v-bind="secondary" :label="$t('receivedDevice.accepted.open')" @click="openCard" />
          <q-btn v-bind="inline" :label="$t('receivedDevice.close')" @click="emit('close')" />
        </div>
      </template>
      <p v-if="inventoryOnly && !inventoryCreated" class="text-grey-8">
        {{ $t('receivedDevice.inventory.hint') }}
      </p>
      <template v-if="inventoryCreated">
        <p role="status">
          {{
            $t(
              inventoryOnly
                ? 'receivedDevice.inventory.created'
                : 'receivedDevice.inventory.assigned',
            )
          }}
        </p>
        <div class="row q-gutter-sm">
          <q-btn
            v-bind="secondary"
            :label="$t('receivedDevice.inventory.open')"
            @click="openCard"
          />
          <q-btn v-bind="inline" :label="$t('receivedDevice.close')" @click="emit('close')" />
        </div>
      </template>

      <div v-show="!pending && !completed && !inventoryCreated">
        <template v-if="!inventoryOnly">
          <q-input
            v-model="explanation"
            outlined
            dense
            maxlength="160"
            :label="$t('receivedDevice.reference')"
          />
          <q-checkbox
            v-if="explanation.trim()"
            v-model="shareReference"
            :label="$t('receivedDevice.share')"
          />
        </template>
        <AssetEditor
          ref="editor"
          inline
          :inactive="inactive || reviewing || pending"
          :definitions="definitions"
          :initial-kind="AssetKind.DEVICE"
          :working="inventory"
          :view="model.View.HARDWARE"
          :receipt="
            inventoryOnly ? undefined : { name: reviewedPlan.materials[material]!.name, submit }
          "
          @edited="touched = true"
          @saved="inventorySaved"
          @close="emit('close')"
        />
      </div>
    </q-card-section>
  </q-card>
</template>
