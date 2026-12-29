<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import HostIdentityEvidence from './HostIdentityEvidence.vue';
import IdentityLayerFinder from './IdentityLayerFinder.vue';
import IdentityMappingEditor from './IdentityMappingEditor.vue';
import IdentityMappingReview from './IdentityMappingReview.vue';
import { AssetKind, call, identityName, key, label, model, type AssetRef } from './api';
import { factName } from './equipment-fields';
import {
  domainDisplay,
  draftOf,
  duplicateOf,
  isNetworkIdentity,
  relationName,
  retainedOf,
  type IdentityDraft,
} from './identity-mapping';
import { useExclusive } from '@/composables/use-exclusive';
import { present } from '@/services/present';
import { useLiveInventoryStore } from '@/stores/live-inventory';

const props = defineProps<{ left: AssetRef; right: AssetRef; working: model.WorkingContext }>();
const emit = defineEmits<{ close: []; changed: [] }>();
const { t } = useI18n();
const inventory = useLiveInventoryStore();
const { busy, error, exclusively } = useExclusive();

/** The server refuses a correction with more mappings. */
const MAX_MAPPINGS = 8;
const primary = { unelevated: true, rounded: true, noCaps: true, color: 'primary' };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };

const step = ref<'compare' | 'decision' | 'mapping' | 'preview' | 'receipt'>('compare');
const comparison = ref<model.HostIdentityComparison>();
const decision = ref(model.IdentityDecision.UNSPECIFIED);
const drafts = ref<IdentityDraft[]>([]);
const plan = ref<model.IdentityCorrectionView>();
const receipt = ref<model.IdentityCorrectionApplied>();
const findingLayers = ref(false);

const kind = computed(() => comparison.value?.left?.item?.kind);
const network = computed(() => isNetworkIdentity(kind.value));
const subjects = computed(() =>
  (['left', 'right'] as const).map((side) => ({ side, subject: comparison.value?.[side] })),
);
const matching = computed(
  () =>
    !!comparison.value?.left?.identity.some(
      ({ claim }) =>
        claim &&
        comparison.value?.right?.identity.some(
          (other) =>
            other.claim &&
            claim.kind === other.claim.kind &&
            claim.namespace === other.claim.namespace &&
            claim.digest === other.claim.digest,
        ),
    ),
);
const evidence = computed(() => {
  if (matching.value) return 'matching';
  return kind.value === AssetKind.PREFIX ? 'prefix' : 'none';
});
const decisions = computed(() => {
  const { KEEP_SEPARATE, DISTINCT_INSTALLATIONS, DUPLICATE_INSTALLATION, DUPLICATE_RESOURCE } =
    model.IdentityDecision;
  const separate = { value: KEEP_SEPARATE, label: t('identityCorrection.decision.separate') };
  if (network.value)
    return [
      separate,
      {
        value: DUPLICATE_RESOURCE,
        label: t(
          `identityCorrection.decision.${kind.value === AssetKind.L2_DOMAIN ? 'segment' : 'prefix'}`,
        ),
      },
    ];
  return [
    separate,
    { value: DISTINCT_INSTALLATIONS, label: t('identityCorrection.decision.installations') },
    { value: DUPLICATE_INSTALLATION, label: t('identityCorrection.decision.duplicate') },
  ];
});
const mapped = computed(() =>
  drafts.value
    .flatMap(({ pair }) => [pair.left?.item?.target, pair.right?.item?.target])
    .filter((target): target is AssetRef => !!target),
);
const context = (expected?: bigint) =>
  model.WorkingContext.create(present({ ...props.working, expected }));

function subjectFields(subject: model.HostIdentitySubject) {
  const own = subject.item?.fields.filter((field) => field.name !== 'name') ?? [];
  return [...own, ...subject.domainFields].map((field) => ({
    name: factName(field.name),
    value: domainDisplay(subject, field),
  }));
}

async function compared(
  left: AssetRef,
  right: AssetRef,
  includeRelations: boolean,
): Promise<model.HostIdentityComparison> {
  const response = await call(
    {
      oneofKind: 'compareHostIdentity',
      compareHostIdentity: model.CompareHostIdentity.create({ left, right, includeRelations }),
    },
    context(),
  );
  if (response.oneofKind !== 'hostIdentityComparison')
    throw Error(t('identityCorrection.errors.comparison'));
  return response.hostIdentityComparison;
}
const load = () =>
  exclusively(async () => {
    comparison.value = undefined;
    comparison.value = await compared(props.left, props.right, false);
  });
const start = () =>
  exclusively(async () => {
    // Prefix membership is checked by the correction owner; this form only consumes physical attachment choices.
    if (!drafts.value.length)
      drafts.value = [
        draftOf(await compared(props.left, props.right, kind.value !== AssetKind.PREFIX)),
      ];
    step.value = 'decision';
  });
function decide() {
  if (decision.value === model.IdentityDecision.KEEP_SEPARATE) emit('close');
  else step.value = 'mapping';
}
const addLayer = (duplicate: AssetRef, retained: AssetRef) =>
  exclusively(async () => {
    if (drafts.value.length === MAX_MAPPINGS)
      throw Error(t('identityCorrection.errors.limit', { count: MAX_MAPPINGS }));
    if (key(duplicate) === key(retained)) throw Error(t('identityCorrection.errors.same'));
    drafts.value.push(draftOf(await compared(duplicate, retained, true), 'right'));
  });

function mapping(draft: IdentityDraft): model.IdentityMapping {
  const duplicate = duplicateOf(draft)?.item;
  return model.IdentityMapping.create(
    present({
      duplicate: duplicate?.target,
      retained: retainedOf(draft)?.item?.target,
      fields:
        duplicate?.fields.map(({ name }) => ({
          name,
          useDuplicate: draft.fields[name] === 'duplicate',
        })) ?? [],
      sources: Object.entries(draft.sources).map(([before, after]) => ({ before, after })),
      attachments: draft.attachments,
    }),
  );
}
async function correct(correction: model.IdentityCorrection, expected: bigint | undefined) {
  return call({ oneofKind: 'correctIdentity', correctIdentity: correction }, context(expected));
}
async function prepare() {
  await exclusively(async () => {
    const response = await correct(
      model.IdentityCorrection.create({
        decision: decision.value,
        mappings: drafts.value.map(mapping),
      }),
      drafts.value[0]?.pair.revision,
    );
    if (response.oneofKind !== 'identityCorrection')
      throw Error(t('identityCorrection.errors.preview'));
    plan.value = response.identityCorrection;
    inventory.read(plan.value.revision);
    for (const draft of drafts.value) draft.pair.revision = plan.value.revision;
    step.value = 'preview';
  });
  if (error.value) error.value = t('identityCorrection.errors.refused', { reason: error.value });
}
const apply = (correction: model.IdentityCorrection, expected: bigint) =>
  exclusively(async () => {
    const response = await correct(correction, expected);
    if (response.oneofKind !== 'identityCorrected')
      throw Error(t('identityCorrection.errors.receipt'));
    receipt.value = response.identityCorrected;
    step.value = 'receipt';
    emit('changed');
  });
function accept() {
  if (plan.value)
    void apply(model.IdentityCorrection.create({ preview: plan.value.id }), plan.value.revision);
}
function undo() {
  if (receipt.value)
    void apply(model.IdentityCorrection.create({ undo: receipt.value.id }), receipt.value.revision);
}
function restart() {
  drafts.value = [];
  plan.value = undefined;
  step.value = 'compare';
  void load();
}
function impact({ before, after }: model.IdentityImpact): string {
  const change = {
    kind: before ? relationName(before.kind) : '',
    from: before?.from?.assetId,
    to: before?.to?.assetId,
  };
  return after
    ? t('identityCorrection.relations.moved', {
        ...change,
        newFrom: after.from?.assetId,
        newTo: after.to?.assetId,
      })
    : t('identityCorrection.relations.removed', change);
}
onMounted(load);
</script>

<template>
  <Dialog :title="$t('identityCorrection.title')" :dismissible="!busy" @close="emit('close')">
    <template v-if="step === 'compare'">
      <q-card-section class="q-gutter-y-md">
        <p v-if="!network">{{ $t('identityCorrection.compare.host') }}</p>
        <p v-if="kind === AssetKind.L2_DOMAIN">{{ $t('identityCorrection.compare.segment') }}</p>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <template v-if="comparison">
          <p>
            {{
              $t('identityCorrection.compare.revision', {
                revision: comparison.revision.toString(),
              })
            }}
          </p>
          <p>{{ $t(`identityCorrection.compare.evidence.${evidence}`) }}</p>
        </template>
        <div v-if="comparison || busy" class="row q-col-gutter-md">
          <div v-for="{ side, subject } in subjects" :key="side" class="col-12 col-sm-6">
            <q-card
              tag="section"
              flat
              bordered
              class="text-break"
              :aria-label="$t(`identityCorrection.compare.${side}`)"
            >
              <q-card-section v-if="subject?.item" class="q-gutter-y-sm">
                <h3>{{ identityName(subject.item, subject.domainFields) }}</h3>
                <p>{{ label(subject.item.kind) }}</p>
                <q-list dense>
                  <q-item
                    v-for="field in subjectFields(subject)"
                    :key="field.name"
                    class="q-px-none"
                  >
                    <q-item-section>
                      <q-item-label caption>{{ field.name }}</q-item-label>
                      <q-item-label>{{ field.value }}</q-item-label>
                    </q-item-section>
                  </q-item>
                </q-list>
                <HostIdentityEvidence :observations="subject.identity" />
                <p v-if="!subject.identity.length && !network">
                  {{ $t('identityCorrection.compare.noEvidence') }}
                </p>
              </q-card-section>
              <q-card-section v-else-if="busy">
                <q-skeleton type="text" width="60%" />
                <q-skeleton type="text" width="40%" />
                <q-skeleton type="rect" height="6rem" />
              </q-card-section>
            </q-card>
          </div>
        </div>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-bind="inline"
          :disable="busy"
          :label="$t('identityCorrection.back')"
          @click="emit('close')"
        />
        <q-btn
          v-if="error"
          v-bind="inline"
          :disable="busy"
          :label="$t('identityCorrection.compare.retry')"
          @click="load"
        />
        <q-btn
          v-bind="primary"
          :disable="busy || !comparison?.left?.item"
          :label="$t('identityCorrection.compare.plan')"
          @click="start"
        />
      </q-card-actions>
    </template>

    <template v-else>
      <q-form @submit="prepare">
        <q-card-section class="q-gutter-y-md">
          <template v-if="step === 'decision'">
            <h3>{{ $t('identityCorrection.decision.title') }}</h3>
            <p>{{ $t('identityCorrection.decision.hint') }}</p>
            <q-option-group
              v-model="decision"
              :options="decisions"
              :disable="busy"
              class="text-break"
              :aria-label="$t('identityCorrection.decision.title')"
            />
            <p v-if="!network" class="text-grey-8">
              {{ $t('identityCorrection.decision.installationHint') }}
            </p>
          </template>

          <template v-else-if="step === 'mapping'">
            <h3>{{ $t('identityCorrection.mapping.title') }}</h3>
            <IdentityMappingEditor
              v-for="(draft, index) in drafts"
              :key="index"
              v-model="drafts[index]!"
              :number="index + 1"
              :network="network"
              :removable="index > 0"
              :disable="busy"
              @remove="drafts.splice(drafts.indexOf(draft), 1)"
            />
            <q-expansion-item
              v-if="decision === model.IdentityDecision.DUPLICATE_INSTALLATION"
              v-model="findingLayers"
              header-class="q-px-none"
              :label="$t('identityCorrection.layers.title')"
            >
              <IdentityLayerFinder
                v-if="findingLayers"
                :mapped="mapped"
                :disable="busy"
                @add="addLayer"
              />
            </q-expansion-item>
            <p class="text-grey-8">{{ $t('identityCorrection.mapping.authority') }}</p>
          </template>

          <template v-else-if="step === 'preview' && plan">
            <h3>{{ $t('identityCorrection.review.title') }}</h3>
            <q-expansion-item
              header-class="q-px-none"
              :label="$t('identityCorrection.review.exact')"
            >
              <q-list dense>
                <q-item
                  v-for="exact in plan.mappings"
                  :key="key(exact.duplicate)"
                  class="q-px-none"
                >
                  <q-item-section class="text-break">{{
                    $t('identityCorrection.mapping.outcome', {
                      duplicate: key(exact.duplicate),
                      retained: key(exact.retained),
                    })
                  }}</q-item-section>
                </q-item>
              </q-list>
            </q-expansion-item>
            <IdentityMappingReview
              v-for="(draft, index) in drafts"
              :key="index"
              :draft="draft"
              :number="index + 1"
              :network="network"
            />
            <section v-if="plan.relations.length">
              <h4>{{ $t('identityCorrection.relations.title') }}</h4>
              <q-list bordered separator class="rounded-borders">
                <q-item v-for="(relation, index) in plan.relations" :key="index">
                  <q-item-section class="text-break">{{ impact(relation) }}</q-item-section>
                </q-item>
              </q-list>
            </section>
            <p>
              {{ $t('identityCorrection.review.commit', { revision: plan.revision.toString() }) }}
            </p>
          </template>

          <template v-else-if="receipt">
            <h3>
              {{
                $t(
                  receipt.undoUntil
                    ? 'identityCorrection.receipt.applied'
                    : 'identityCorrection.receipt.reversed',
                )
              }}
            </h3>
            <p>
              {{
                $t('identityCorrection.receipt.revision', { revision: receipt.revision.toString() })
              }}
            </p>
            <p v-if="receipt.undoUntil">
              {{
                $t('identityCorrection.receipt.undo', {
                  time: new Date(Number(receipt.undoUntil)).toLocaleString(),
                })
              }}
            </p>
          </template>

          <q-banner v-if="error" role="alert" rounded inline-actions class="bg-negative text-white">
            {{ error }}
            <template v-if="step !== 'receipt'" #action
              ><q-btn
                flat
                rounded
                no-caps
                :disable="busy"
                :label="$t('identityCorrection.reload')"
                @click="restart"
            /></template>
          </q-banner>
        </q-card-section>

        <q-card-actions align="right">
          <template v-if="step === 'decision'">
            <q-btn
              v-bind="inline"
              :disable="busy"
              :label="$t('identityCorrection.back')"
              @click="step = 'compare'"
            />
            <q-btn
              v-bind="primary"
              :disable="busy || decision === model.IdentityDecision.UNSPECIFIED"
              :label="$t('identityCorrection.decision.continue')"
              @click="decide"
            />
          </template>
          <template v-else-if="step === 'mapping'">
            <q-btn
              v-bind="inline"
              :disable="busy"
              :label="$t('identityCorrection.back')"
              @click="step = 'decision'"
            />
            <q-btn
              v-bind="primary"
              type="submit"
              :disable="busy"
              :loading="busy"
              :label="$t('identityCorrection.mapping.prepare')"
            />
          </template>
          <template v-else-if="step === 'preview'">
            <q-btn
              v-bind="inline"
              :disable="busy"
              :label="$t('identityCorrection.back')"
              @click="step = 'mapping'"
            />
            <q-btn
              v-bind="primary"
              :disable="busy"
              :loading="busy"
              :label="$t('identityCorrection.review.accept')"
              @click="accept"
            />
          </template>
          <template v-else-if="receipt">
            <q-btn
              v-if="receipt.undoUntil"
              v-bind="inline"
              color="negative"
              :disable="busy"
              :label="$t('identityCorrection.receipt.reverse')"
              @click="undo"
            />
            <q-btn
              v-bind="primary"
              :disable="busy"
              :label="$t('identityCorrection.receipt.close')"
              @click="emit('close')"
            />
          </template>
        </q-card-actions>
      </q-form>
    </template>
  </Dialog>
</template>
