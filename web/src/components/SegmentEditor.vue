<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, model, key, identityName, requestMessage, AssetKind as K } from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { provenNotCommitted } from '@/services/mutation-outcome';
import { present } from '@/services/present';

const props = defineProps<{
  subjects: model.Item[];
  membership?: model.SegmentMembership | undefined;
}>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();

const NAME_BYTES = 160;
const control = { outlined: true, dense: true };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };

type Participant = {
  subject: model.Item;
  interface?: model.Item | undefined;
  relationId?: string | undefined;
  options?: model.Page;
  search: string;
};

const mode = ref<'new' | 'existing'>(props.membership ? 'existing' : 'new');
const chosen = ref<model.Item | undefined>(props.membership?.segment);
const name = ref('');
const search = ref('');
const options = ref(model.Page.create());
const memberships = ref(model.SegmentMembershipPage.create());
const participants = ref<Participant[]>(
  props.subjects.map((subject) => ({
    subject,
    search: '',
    interface: props.membership?.source?.kind === K.INTERFACE ? props.membership.source : undefined,
    relationId: props.membership?.relation?.relationId,
  })),
);
const reviewed = ref<{
  request: model.Segment;
  working: model.WorkingContext;
  value: model.SegmentReview;
}>();
/** A submitted command whose result is not known. Only the same command may follow it. */
const pending = ref(false);
const { busy, error, exclusively } = useExclusive();

const modes = (['new', 'existing'] as const).map((value) => ({
  value,
  label: t(`segmentEditor.modes.${value}`),
}));
const nameRules = [
  (value: string | null) =>
    new TextEncoder().encode(value ?? '').byteLength <= NAME_BYTES ||
    t('segmentEditor.nameTooLong'),
];
const submitLabel = computed(() => {
  if (!reviewed.value) return t('segmentEditor.review');
  return t(pending.value ? 'segmentEditor.retry' : 'segmentEditor.save');
});

const shortId = (id: string | undefined) => id?.slice(-8) ?? '';
const targets = computed(() =>
  props.subjects.flatMap((item) => (item.target ? [item.target] : [])),
);
const context = () =>
  model.WorkingContext.create({
    roots: [
      ...targets.value,
      ...(mode.value === 'existing' && chosen.value?.target ? [chosen.value.target] : []),
    ],
  });
const entriesBetween = (participant: Participant, segment: model.Item) =>
  memberships.value.entries.filter(
    (entry) =>
      key(entry.subject?.target) === key(participant.subject.target) &&
      key(entry.segment?.target) === key(segment.target),
  );
const common = computed(() => {
  const groups = new Map<string, { item: model.Item; subjects: Set<string> }>();
  for (const entry of memberships.value.entries) {
    if (!entry.segment || !entry.subject) continue;
    const id = key(entry.segment.target);
    const group = groups.get(id) ?? { item: entry.segment, subjects: new Set<string>() };
    group.subjects.add(key(entry.subject.target));
    groups.set(id, group);
  }
  return [...groups.values()]
    .filter((group) => props.subjects.every((subject) => group.subjects.has(key(subject.target))))
    .map((group) => group.item);
});
function assertions(participant: Participant) {
  if (mode.value !== 'existing' || !chosen.value) return [];
  return entriesBetween(participant, chosen.value).flatMap((entry) =>
    entry.relation
      ? [
          {
            value: entry.relation.relationId,
            label: t('segmentEditor.refine', {
              name: identityName(entry.source),
              id: shortId(entry.relation.relationId),
            }),
          },
        ]
      : [],
  );
}
function interfaceHint(participant: Participant, item: model.Item) {
  const known = participant.options?.contexts.find(
    (entry) => key(entry.target) === key(item.target),
  );
  return [
    ...(known?.owners.map((owner) => owner.name) ?? []),
    ...(known?.addresses ?? []),
    shortId(item.target?.assetId),
  ]
    .filter(Boolean)
    .join(' · ');
}

watch(
  mode,
  (value) => {
    if (value === 'new')
      for (const participant of participants.value) participant.relationId = undefined;
  },
  { flush: 'sync' },
);
function refine(participant: Participant, relationId: string) {
  const entry = memberships.value.entries.find(
    (candidate) => candidate.relation?.relationId === relationId,
  );
  participant.interface = entry?.source?.kind === K.INTERFACE ? entry.source : undefined;
  participant.relationId = relationId;
}
function choose(item: model.Item) {
  chosen.value = item;
  mode.value = 'existing';
  for (const participant of participants.value) {
    participant.relationId = undefined;
    const [relation, ...others] = entriesBetween(participant, item).flatMap((entry) =>
      entry.relation ? [entry.relation] : [],
    );
    if (relation && !others.length) refine(participant, relation.relationId);
  }
}
function addAnother(participant: Participant) {
  participant.relationId = undefined;
  participant.interface = undefined;
}

function findSegments(cursor?: string) {
  return exclusively(async () => {
    const reply = await call({
      oneofKind: 'query',
      query: model.Query.create(
        present({
          kinds: [K.L2_DOMAIN],
          columns: ['name'],
          search: search.value,
          limit: 25,
          cursor,
        }),
      ),
    });
    if (reply.oneofKind !== 'page') throw Error(t('segmentEditor.errors.segments'));
    options.value = reply.page;
  });
}
function loadMemberships(cursor?: string) {
  return exclusively(async () => {
    const reply = await call(
      {
        oneofKind: 'segmentMemberships',
        segmentMemberships: model.SegmentMemberships.create(
          present({ targets: targets.value, cursor }),
        ),
      },
      context(),
    );
    if (reply.oneofKind !== 'segmentMembershipPage')
      throw Error(t('segmentEditor.errors.memberships'));
    const page = reply.segmentMembershipPage;
    memberships.value = {
      ...page,
      entries: [...(cursor ? memberships.value.entries : []), ...page.entries],
    };
  });
}
function findInterfaces(participant: Participant, cursor?: string) {
  const subject = participant.subject.target;
  if (!subject) return;
  return exclusively(async () => {
    const reply = await call(
      {
        oneofKind: 'segmentInterfaces',
        segmentInterfaces: model.SegmentInterfaces.create(
          present({ subject, search: participant.search, cursor }),
        ),
      },
      model.WorkingContext.create({ roots: [subject] }),
    );
    if (reply.oneofKind !== 'page') throw Error(t('segmentEditor.errors.interfaces'));
    participant.options = reply.page;
  });
}

function review() {
  return exclusively(async () => {
    const existing = mode.value === 'existing' ? chosen.value?.target : undefined;
    if (mode.value === 'existing' && !existing) throw Error(t('segmentEditor.errors.choose'));
    const request = model.Segment.create(
      present({
        target: existing,
        name: mode.value === 'new' && name.value ? name.value : undefined,
        participants: participants.value.map((entry) =>
          present({
            subject: entry.subject.target,
            interface: entry.interface?.target,
            relationId: entry.relationId,
          }),
        ),
      }),
    );
    const working = context();
    const reply = await call({ oneofKind: 'previewSegment', previewSegment: request }, working);
    if (reply.oneofKind !== 'segmentReview') throw Error(t('segmentEditor.errors.review'));
    working.expected = reply.segmentReview.revision;
    reviewed.value = { request, working, value: reply.segmentReview };
  });
}
function save({ request, working }: { request: model.Segment; working: model.WorkingContext }) {
  return exclusively(async () => {
    const retrying = pending.value;
    pending.value = true;
    try {
      const reply = await call({ oneofKind: 'segment', segment: request }, working);
      if (reply.oneofKind !== 'mutation') throw Error(t('segmentEditor.errors.receipt'));
    } catch (failure) {
      const reason = requestMessage(failure);
      // A rejected retry cannot settle an earlier attempt that may still have committed.
      if (retrying || !provenNotCommitted(failure))
        throw Error(t('segmentEditor.errors.uncertain', { reason }), { cause: failure });
      pending.value = false;
      reviewed.value = undefined;
      throw Error(t('segmentEditor.errors.refused', { reason }), { cause: failure });
    }
    emit('saved');
  });
}
function submit() {
  return reviewed.value ? save(reviewed.value) : review();
}
function back() {
  if (reviewed.value && !pending.value) reviewed.value = undefined;
  else emit('close');
}
onMounted(() => loadMemberships());
</script>

<template>
  <Dialog :title="$t('segmentEditor.title')" :dismissible="!busy" @close="back">
    <q-form @submit="submit">
      <q-card-section class="q-gutter-y-md text-break">
        <p class="text-grey-8">{{ $t('segmentEditor.hint') }}</p>
        <template v-if="!reviewed">
          <q-card flat bordered role="group" :aria-label="$t('segmentEditor.segment')">
            <q-card-section class="q-gutter-y-sm">
              <h3>{{ $t('segmentEditor.segment') }}</h3>
              <q-option-group v-model="mode" :disable="busy" :options="modes" />
              <q-input
                v-if="mode === 'new'"
                v-model="name"
                v-bind="control"
                :maxlength="NAME_BYTES"
                :disable="busy"
                :label="$t('segmentEditor.name')"
                :rules="nameRules"
                lazy-rules
              />
              <template v-else>
                <div>
                  {{
                    $t('segmentEditor.selected', {
                      name: chosen ? identityName(chosen) : $t('segmentEditor.none'),
                    })
                  }}
                  <small v-if="chosen" class="text-grey-8"
                    >· {{ shortId(chosen.target?.assetId) }}</small
                  >
                </div>
                <q-input
                  v-model="search"
                  v-bind="control"
                  maxlength="256"
                  :disable="busy"
                  :label="$t('segmentEditor.search')"
                  @keydown.enter.prevent="findSegments()"
                >
                  <template #after>
                    <q-btn
                      v-bind="inline"
                      :disable="busy"
                      :label="$t('segmentEditor.find')"
                      @click="findSegments()"
                    />
                  </template>
                </q-input>
                <q-list v-if="options.items.length" separator>
                  <q-item v-for="item in options.items" :key="key(item.target)" class="q-px-none">
                    <q-item-section>
                      <q-item-label>{{ identityName(item) }}</q-item-label>
                      <q-item-label caption>{{ shortId(item.target?.assetId) }}</q-item-label>
                    </q-item-section>
                    <q-item-section side>
                      <q-btn
                        v-bind="inline"
                        :disable="busy"
                        :label="$t('segmentEditor.choose')"
                        @click="choose(item)"
                      />
                    </q-item-section>
                  </q-item>
                </q-list>
                <q-btn
                  v-if="options.next"
                  v-bind="inline"
                  :disable="busy"
                  :label="$t('segmentEditor.more')"
                  @click="findSegments(options.next)"
                />
              </template>
              <section v-if="common.length">
                <h3>{{ $t('segmentEditor.common') }}</h3>
                <p class="text-grey-8">{{ $t('segmentEditor.commonHint') }}</p>
                <div class="row q-gutter-sm">
                  <q-btn
                    v-for="item in common"
                    :key="key(item.target)"
                    v-bind="secondary"
                    :disable="busy"
                    :label="identityName(item)"
                    @click="choose(item)"
                  />
                </div>
              </section>
              <q-btn
                v-if="memberships.next"
                v-bind="inline"
                :disable="busy"
                :label="$t('segmentEditor.moreMemberships')"
                @click="loadMemberships(memberships.next)"
              />
            </q-card-section>
          </q-card>
          <q-card
            v-for="participant in participants"
            :key="key(participant.subject.target)"
            flat
            bordered
            role="group"
            :aria-label="identityName(participant.subject)"
          >
            <q-card-section class="q-gutter-y-sm">
              <h3>{{ identityName(participant.subject) }}</h3>
              <div>
                {{
                  $t('segmentEditor.interface', {
                    name: participant.interface
                      ? identityName(participant.interface)
                      : $t('segmentEditor.interfaceUnknown'),
                  })
                }}
              </div>
              <q-option-group
                v-if="assertions(participant).length"
                :model-value="participant.relationId"
                :disable="busy"
                :options="assertions(participant)"
                :aria-label="$t('segmentEditor.assertions')"
                @update:model-value="refine(participant, $event)"
              />
              <q-btn
                v-if="participant.relationId"
                v-bind="inline"
                :disable="busy"
                :label="$t('segmentEditor.addAnother')"
                @click="addAnother(participant)"
              />
              <q-input
                v-model="participant.search"
                v-bind="control"
                maxlength="256"
                :disable="busy"
                :label="$t('segmentEditor.searchInterface')"
                @keydown.enter.prevent="findInterfaces(participant)"
              />
              <q-btn
                v-bind="inline"
                :disable="busy"
                :label="$t('segmentEditor.findInterfaces')"
                @click="findInterfaces(participant)"
              />
              <q-list v-if="participant.options?.items.length" separator>
                <q-item
                  v-for="item in participant.options.items"
                  :key="key(item.target)"
                  class="q-px-none"
                >
                  <q-item-section>
                    <q-item-label>{{ identityName(item) }}</q-item-label>
                    <q-item-label caption>{{ interfaceHint(participant, item) }}</q-item-label>
                  </q-item-section>
                  <q-item-section side>
                    <q-btn
                      v-bind="inline"
                      :disable="busy"
                      :label="$t('segmentEditor.useInterface')"
                      @click="participant.interface = item"
                    />
                  </q-item-section>
                </q-item>
              </q-list>
              <div
                v-if="participant.options?.next || participant.interface"
                class="row q-gutter-sm"
              >
                <q-btn
                  v-if="participant.options?.next"
                  v-bind="inline"
                  :disable="busy"
                  :label="$t('segmentEditor.moreInterfaces')"
                  @click="findInterfaces(participant, participant.options.next)"
                />
                <q-btn
                  v-if="participant.interface"
                  v-bind="inline"
                  :disable="busy"
                  :label="$t('segmentEditor.forgetInterface')"
                  @click="participant.interface = undefined"
                />
              </div>
            </q-card-section>
          </q-card>
        </template>
        <section v-else :aria-label="$t('segmentEditor.summary.region')">
          <h3>{{ $t('segmentEditor.summary.title') }}</h3>
          <p>
            {{
              reviewed.value.segment
                ? identityName(reviewed.value.segment)
                : name || $t('segmentEditor.summary.unnamed')
            }}
          </p>
          <q-list separator>
            <q-item
              v-for="entry in reviewed.value.participants"
              :key="key(entry.subject?.target)"
              class="q-px-none"
            >
              <q-item-section>
                <q-item-label>{{
                  $t('segmentEditor.summary.participation', {
                    subject: identityName(entry.subject),
                    interface: entry.interface
                      ? identityName(entry.interface)
                      : $t('segmentEditor.summary.unknown'),
                  })
                }}</q-item-label>
                <q-item-label v-if="entry.relation" caption>{{
                  $t('segmentEditor.summary.preserved', { id: shortId(entry.relation.relationId) })
                }}</q-item-label>
              </q-item-section>
            </q-item>
          </q-list>
          <p class="text-grey-8">{{ $t('segmentEditor.summary.hint') }}</p>
        </section>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-bind="secondary"
          :disable="busy"
          :label="$t(pending ? 'segmentEditor.closeUnresolved' : 'segmentEditor.back')"
          @click="back"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="submitLabel"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
