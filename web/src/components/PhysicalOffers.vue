<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, model, requestMessage, type AssetRef } from './api';
import { micrometres, millimetres, signedMicrometres } from './physical-units';
import RecordedMeanwhile from './RecordedMeanwhile.vue';
import { useCurrentRead } from '@/composables/use-current-read';
import { useDraft } from '@/composables/use-draft';
import { useExclusive } from '@/composables/use-exclusive';
import { usePhysicalRules } from '@/composables/use-physical-rules';
import { useRules } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{ target: AssetRef; working: model.WorkingContext; inactive: boolean }>();
const emit = defineEmits<{ changed: [] }>();
const { t } = useI18n();
const { required } = useRules();
const { length: lengthRules, coordinate: originRules } = usePhysicalRules();
const { busy, error, exclusively, quietly } = useExclusive();

const RECIPIENT_BYTES = 128;
const AXES = ['x', 'y', 'z'] as const;
const DISCLOSURES = ['mass', 'power', 'cooling'] as const;
const control = { outlined: true, dense: true, lazyRules: true };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const recipientRules = [
  ...required,
  (value: string | null) =>
    new TextEncoder().encode(value ?? '').byteLength <= RECIPIENT_BYTES ||
    t('physicalOffers.identityTooLong', { most: RECIPIENT_BYTES }),
];

const opened = ref(false);
const notice = ref('');
/** The revision of the last answer, which may be newer than the shown list. */
const revision = ref<bigint>();
const listRevision = ref<bigint>();
const loaded = computed(() => listRevision.value !== undefined);
/** The offer after which the shown page starts, absent for the first page. */
const shownAfter = ref<string>();
const offers = ref<model.PhysicalOffer[]>([]);
const next = ref<string>();
const { editing, draft, draftNumber, conflicts, edit, follow, take } = useDraft(draftOf);
const blocked = computed(() => busy.value || props.inactive);

function regionOf(volume?: model.PhysicalVolume) {
  const extent = (axis: (typeof AXES)[number]) => {
    const known = volume?.[axis];
    return {
      start: known ? millimetres(known.startUm) : '',
      length: known ? millimetres(known.lengthUm) : '',
    };
  };
  return { x: extent('x'), y: extent('y'), z: extent('z') };
}
function draftOf(offer?: model.PhysicalOffer) {
  return {
    name: offer?.name ?? '',
    recipient: offer?.recipient ?? '',
    mass: offer?.mass ?? false,
    power: offer?.power ?? false,
    cooling: offer?.cooling ?? false,
    region: regionOf(offer?.region),
  };
}
function fieldLabel(path: string) {
  const [field = '', axis = '', side] = path.split('.');
  if (field === 'region')
    return t(side === 'start' ? 'physicalOffers.origin' : 'physicalOffers.length', {
      axis: axis.toUpperCase(),
    });
  if (field === 'name') return t('physicalOffers.name');
  return field === 'recipient'
    ? t('physicalOffers.identity')
    : t(`physicalOffers.disclosures.${field}`);
}
async function ask(action: model.Physical['action']) {
  const reply = await call(
    { oneofKind: 'physical', physical: { action } },
    present({ ...props.working, expected: revision.value }),
  );
  if (reply.oneofKind !== 'physical') throw Error(t('physicalOffers.errors.unavailable'));
  return reply.physical;
}
async function invoke(action: model.Physical['action']) {
  const answer = await ask(action);
  revision.value = answer.revision;
  return answer;
}
function run(action: () => Promise<void>) {
  notice.value = '';
  return exclusively(action);
}
const readPage = (after?: string) =>
  ask({ oneofKind: 'offers', offers: present({ enclosure: props.target, after }) });
function show(view: model.PhysicalView) {
  revision.value = view.revision;
  offers.value = view.offers;
  next.value = view.next;
  listRevision.value = view.revision;
  follow(view.offers, (offer, chosen) => offer.id === chosen.id);
}
async function load(after?: string) {
  show(await readPage(after));
  shownAfter.value = after;
}
function useEnvelope() {
  return run(async () => {
    const view = await invoke({
      oneofKind: 'read',
      read: { enclosure: props.target, occupants: false },
    });
    const volume = view.definitions[0]?.volume;
    draft.value.region = regionOf(volume);
    if (!volume) throw Error(t('physicalOffers.errors.geometry'));
  });
}
function record(offer: model.PhysicalOffer, outcome: string) {
  return run(async () => {
    const [saved] = (await invoke({ oneofKind: 'offer', offer: { offer } })).offers;
    notice.value = outcome;
    emit('changed');
    if (!saved) throw Error(t('physicalOffers.errors.incomplete'));
    edit(saved);
    // The profile is already recorded: a failed read must not look like a failed save.
    try {
      await load();
    } catch (failure) {
      error.value = t('physicalOffers.errors.refresh', { reason: requestMessage(failure) });
    }
  });
}
function save() {
  const { region, ...entered } = draft.value;
  const extent = (axis: (typeof AXES)[number]) => ({
    startUm: signedMicrometres(region[axis].start),
    lengthUm: micrometres(region[axis].length),
  });
  return record(
    model.PhysicalOffer.create({
      ...editing.value,
      ...entered,
      enclosure: props.target,
      region: { x: extent('x'), y: extent('y'), z: extent('z') },
    }),
    t('physicalOffers.saved'),
  );
}
function revoke(offer: model.PhysicalOffer) {
  return record(
    model.PhysicalOffer.create({ ...offer, revoked: true }),
    t('physicalOffers.stopped'),
  );
}
watch(opened, (shown) => {
  if (shown && !loaded.value) void run(() => load());
});
// The outcome of the person's own save stays on the screen.
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => (opened.value ? listRevision.value : undefined),
  busy: () => blocked.value,
  read: () => quietly(() => readPage(shownAfter.value), show),
});
</script>

<template>
  <q-card flat bordered class="physical-offers q-my-md">
    <q-expansion-item v-model="opened" :label="$t('physicalOffers.title')">
      <div v-if="opened" class="q-pa-md q-gutter-y-md text-break">
        <p class="text-grey-8">{{ $t('physicalOffers.hint') }}</p>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <p v-if="notice" role="status">{{ notice }}</p>
        <q-skeleton v-if="busy && !loaded" type="QToolbar" />
        <template v-if="loaded">
          <q-list v-if="offers.length" separator>
            <q-item v-for="(offer, index) in offers" :key="offer.id ?? index" class="q-px-none">
              <q-item-section>
                <q-item-label
                  ><strong>{{ offer.name }}</strong> ·
                  {{
                    $t(offer.revoked ? 'physicalOffers.revoked' : 'physicalOffers.active')
                  }}</q-item-label
                >
                <q-item-label caption>{{
                  $t('physicalOffers.recipient', { recipient: offer.recipient })
                }}</q-item-label>
                <q-item-label caption
                  >{{ $t('physicalOffers.profile') }} <code>{{ offer.id }}</code></q-item-label
                >
                <div>
                  <q-btn
                    v-bind="inline"
                    :disable="blocked"
                    :label="$t('physicalOffers.edit', { name: offer.name })"
                    @click="edit(offer)"
                  />
                </div>
              </q-item-section>
            </q-item>
          </q-list>
          <div class="row q-gutter-sm">
            <q-btn
              v-bind="inline"
              :disable="blocked"
              :label="$t('physicalOffers.first')"
              @click="run(() => load())"
            />
            <q-btn
              v-if="next"
              v-bind="inline"
              :disable="blocked"
              :label="$t('physicalOffers.next')"
              @click="run(() => load(next))"
            />
          </div>
          <q-form :key="draftNumber" class="q-gutter-y-sm" @submit="save">
            <h4 class="q-mb-none">
              {{ $t(editing ? 'physicalOffers.editing' : 'physicalOffers.creating') }}
            </h4>
            <q-input
              v-model="draft.name"
              v-bind="control"
              maxlength="160"
              :disable="blocked"
              :label="$t('physicalOffers.name')"
              :rules="required"
            />
            <q-input
              v-model="draft.recipient"
              v-bind="control"
              :maxlength="RECIPIENT_BYTES"
              :disable="blocked"
              :label="$t('physicalOffers.identity')"
              :rules="recipientRules"
            />
            <div class="q-pb-sm">
              <q-btn
                v-bind="secondary"
                :disable="blocked"
                :label="$t('physicalOffers.useEnvelope')"
                @click="useEnvelope"
              />
            </div>
            <div v-for="axis in AXES" :key="axis" class="row q-col-gutter-sm">
              <q-input
                v-model="draft.region[axis].start"
                v-bind="control"
                class="col-12 col-sm-6"
                maxlength="21"
                inputmode="decimal"
                :disable="blocked"
                :label="$t('physicalOffers.origin', { axis: axis.toUpperCase() })"
                :rules="originRules"
              />
              <q-input
                v-model="draft.region[axis].length"
                v-bind="control"
                class="col-12 col-sm-6"
                maxlength="20"
                inputmode="decimal"
                :disable="blocked"
                :label="$t('physicalOffers.length', { axis: axis.toUpperCase() })"
                :rules="lengthRules"
              />
            </div>
            <div v-for="disclosure in DISCLOSURES" :key="disclosure">
              <q-checkbox
                v-model="draft[disclosure]"
                :disable="blocked"
                :label="$t(`physicalOffers.disclosures.${disclosure}`)"
              />
            </div>
            <RecordedMeanwhile
              :conflicts="conflicts"
              :label="fieldLabel"
              :disable="blocked"
              @take="take"
            />
            <div class="row q-gutter-sm">
              <q-btn
                type="submit"
                unelevated
                rounded
                no-caps
                color="primary"
                :disable="blocked"
                :label="$t('physicalOffers.save')"
              />
              <q-btn
                v-if="editing && !editing.revoked"
                outline
                rounded
                no-caps
                color="negative"
                :disable="blocked"
                :label="$t('physicalOffers.revoke')"
                @click="revoke(editing)"
              />
              <q-btn
                v-if="editing"
                v-bind="secondary"
                :disable="blocked"
                :label="$t('physicalOffers.another')"
                @click="edit()"
              />
            </div>
          </q-form>
        </template>
      </div>
    </q-expansion-item>
  </q-card>
</template>
