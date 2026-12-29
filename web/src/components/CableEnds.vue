<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, model, key, input, requestMessage, type AssetRef } from './api';
import { parseChannels } from './channel-list';
import MatingEditor from './MatingEditor.vue';
import RecordedMeanwhile from './RecordedMeanwhile.vue';
import { useCurrentRead } from '@/composables/use-current-read';
import { useDraft } from '@/composables/use-draft';
import { useExclusive } from '@/composables/use-exclusive';
import { useMatingText } from '@/composables/use-mating-text';
import { usePhysicalRules } from '@/composables/use-physical-rules';
import { useRules } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{ target: AssetRef; working: model.WorkingContext; inactive: boolean }>();
const emit = defineEmits<{ changed: [] }>();
const { t } = useI18n();
const { required } = useRules();
const { channels: channelRules } = usePhysicalRules();
const { matingLabel, matingText } = useMatingText();
const { busy, error, exclusively, quietly } = useExclusive();

const control = { outlined: true, dense: true, lazyRules: true };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const keyRules = [
  (value: string | null) => /^[A-Za-z0-9_.:-]+$/.test(value ?? '') || t('cableEnds.keyRule'),
];

const view = ref(model.PhysicalView.create());
const opened = ref(false);
/** The end after which the shown page starts, absent for the first page. */
const shownAfter = ref<string>();
const { editing, draft, draftNumber, conflicts, edit, follow, take } = useDraft(draftOf);
const blocked = computed(() => busy.value || props.inactive);
const fieldLabel = (path: string) => matingLabel(path) ?? t(`cableEnds.${path}`);

function draftOf(end?: model.PhysicalCableEnd) {
  return {
    key: end?.key ?? '',
    name: end?.name ?? '',
    basis: end?.basis ?? '',
    connector: end?.connector ?? '',
    channels: end?.channels.join(', ') ?? '',
    mating: end?.mating && model.PhysicalMating.clone(end.mating),
  };
}
function portName(port: AssetRef | undefined) {
  const item = view.value.items.find((candidate) => key(candidate.target) === key(port));
  return input(item?.fields.find((field) => field.name === 'name')) || t('cableEnds.port');
}
function attachment({ attachment: known }: model.PhysicalCableEnd) {
  if (known.oneofKind === 'connected')
    return t('cableEnds.attached', { port: portName(known.connected.port) });
  return t(known.oneofKind === 'loose' ? 'cableEnds.loose' : 'cableEnds.unknown');
}

async function invoke(action: model.Physical['action']) {
  const reply = await call(
    { oneofKind: 'physical', physical: { action } },
    { ...props.working, expected: view.value.revision },
  );
  if (reply.oneofKind !== 'physical') throw Error(t('cableEnds.errors.unavailable'));
  return reply.physical;
}
const readPage = (after?: string) =>
  invoke({ oneofKind: 'cableEnds', cableEnds: present({ cable: props.target, after }) });
function show(page: model.PhysicalView) {
  view.value = page;
  follow(page.cableEnds, (end, chosen) => end.key === chosen.key);
}
async function read(after?: string) {
  show(await readPage(after));
  shownAfter.value = after;
}
function load(after?: string) {
  return exclusively(async () => {
    await read(after);
    opened.value = true;
  });
}
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => (opened.value ? view.value.revision : undefined),
  busy: () => blocked.value,
  read: () => quietly(() => readPage(shownAfter.value), show),
});
function save() {
  return exclusively(async () => {
    const { connector, channels, ...entered } = draft.value;
    const end = model.PhysicalCableEnd.create(
      present({ ...entered, connector: connector || undefined, channels: parseChannels(channels) }),
    );
    const recorded = await invoke({
      oneofKind: 'cableEnd',
      cableEnd: present({ cable: props.target, expected: editing.value?.revision, end }),
    });
    view.value.revision = recorded.revision;
    edit();
    emit('changed');
    // The definition is already recorded: a failed read must not look like a failed save.
    try {
      await read();
    } catch (failure) {
      error.value = t('cableEnds.errors.refresh', { reason: requestMessage(failure) });
    }
  });
}
</script>

<template>
  <section class="q-my-md q-gutter-y-md text-break" :aria-label="$t('cableEnds.region')">
    <q-btn v-bind="secondary" :disable="blocked" :label="$t('cableEnds.inspect')" @click="load()" />
    <template v-if="opened">
      <p class="text-grey-8">{{ $t('cableEnds.hint') }}</p>
      <q-list v-if="view.cableEnds.length" separator>
        <q-item v-for="end in view.cableEnds" :key="end.key" class="q-px-none">
          <q-item-section>
            <q-item-label
              ><strong>{{ end.name }}</strong> · {{ end.key
              }}<template v-if="end.connector"> · {{ end.connector }}</template></q-item-label
            >
            <q-item-label caption>{{ $t('cableEnds.source', { basis: end.basis }) }}</q-item-label>
            <q-item-label>{{ attachment(end) }}</q-item-label>
            <q-item-label v-if="end.intendedPort">{{
              $t('cableEnds.intended', { port: portName(end.intendedPort) })
            }}</q-item-label>
            <div>
              <q-btn
                v-bind="inline"
                :disable="blocked"
                :label="$t('cableEnds.edit', { name: end.name })"
                @click="edit(end)"
              />
            </div>
          </q-item-section>
        </q-item>
      </q-list>
      <p v-else>{{ $t('cableEnds.none') }}</p>
      <nav class="row q-gutter-sm" :aria-label="$t('cableEnds.pages')">
        <q-btn v-bind="inline" :disable="blocked" :label="$t('cableEnds.first')" @click="load()" />
        <q-btn
          v-if="view.next"
          v-bind="inline"
          :disable="blocked"
          :label="$t('cableEnds.next')"
          @click="load(view.next)"
        />
      </nav>
      <q-form :key="draftNumber" class="q-gutter-y-sm" @submit="save">
        <h4 class="q-mb-none">{{ $t(editing ? 'cableEnds.editing' : 'cableEnds.recording') }}</h4>
        <q-input
          v-model="draft.key"
          v-bind="control"
          maxlength="64"
          :disable="blocked || !!editing"
          :label="$t('cableEnds.key')"
          :rules="keyRules"
        />
        <q-input
          v-model="draft.name"
          v-bind="control"
          maxlength="128"
          :disable="blocked"
          :label="$t('cableEnds.name')"
          :rules="required"
        />
        <q-input
          v-model="draft.basis"
          v-bind="control"
          maxlength="512"
          :disable="blocked"
          :label="$t('cableEnds.basis')"
          :rules="required"
        />
        <q-input
          v-model="draft.connector"
          v-bind="control"
          maxlength="128"
          :disable="blocked"
          :label="$t('cableEnds.connector')"
        />
        <q-input
          v-model="draft.channels"
          v-bind="control"
          maxlength="384"
          :disable="blocked"
          :label="$t('cableEnds.channels')"
          :placeholder="$t('physical.channelsExample')"
          :rules="channelRules"
        />
        <p class="text-grey-8">{{ $t('cableEnds.channelsHint') }}</p>
        <MatingEditor v-model="draft.mating" :disable="blocked" />
        <RecordedMeanwhile
          :conflicts="conflicts"
          :label="fieldLabel"
          :text="matingText"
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
            :label="$t('cableEnds.save')"
          />
          <q-btn
            v-if="editing"
            v-bind="secondary"
            :disable="blocked"
            :label="$t('cableEnds.another')"
            @click="edit()"
          />
        </div>
      </q-form>
    </template>
    <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
      error
    }}</q-banner>
  </section>
</template>
