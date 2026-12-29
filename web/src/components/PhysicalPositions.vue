<script setup lang="ts">
import { ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, input, key, model, type AssetRef } from './api';
import RecordedMeanwhile from './RecordedMeanwhile.vue';
import { useCurrentRead } from '@/composables/use-current-read';
import { useDraft } from '@/composables/use-draft';
import { useExclusive } from '@/composables/use-exclusive';
import { useRules } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{ target: AssetRef; working: model.WorkingContext }>();
const emit = defineEmits<{ open: [target: AssetRef]; changed: [] }>();
const { t } = useI18n();
const { required } = useRules();
const { busy, error, exclusively, quietly } = useExclusive();

const PAGE_SIZE = 25;
const { PhysicalComponentKind: Kind } = model;
const control = { outlined: true, dense: true, lazyRules: true };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const kindName = (kind: model.PhysicalComponentKind) => t(`physical.components.${Kind[kind]}`);
const kindOptions = Object.values(Kind)
  .filter((kind) => typeof kind === 'number')
  .map((value) => ({ value, label: kindName(value) }));

const opened = ref(false);
const view = ref<model.PhysicalView>();
const pages = ref<(string | undefined)[]>([undefined]);
const { editing, draft, draftNumber, conflicts, edit, follow, take } = useDraft(draftOf);
const FIELD_LABELS: Record<string, string> = {
  structuralKey: 'physicalPositions.key',
  name: 'physicalPositions.name',
  componentKind: 'physicalPositions.kind',
};
const fieldLabel = (path: string) => t(FIELD_LABELS[path] ?? path);
const fieldText = (path: string, value: unknown) =>
  path === 'componentKind' ? kindName(value as model.PhysicalComponentKind) : undefined;

function title(target: AssetRef | undefined) {
  const item = view.value?.items.find((candidate) => key(candidate.target) === key(target));
  return input(item?.fields.find((field) => field.name === 'name'));
}
function draftOf(position?: model.PhysicalPosition) {
  return {
    structuralKey: position?.structuralKey ?? '',
    name: position ? title(position.target) : '',
    componentKind: position?.componentKind ?? Kind.UNSPECIFIED,
  };
}
async function request(action: model.Physical['action']) {
  const reply = await call(
    { oneofKind: 'physical', physical: { action } },
    present({ ...props.working, expected: view.value?.revision }),
  );
  if (reply.oneofKind !== 'physical') throw Error(t('physicalPositions.unavailable'));
  return reply.physical;
}
const readPage = (after?: string) =>
  request({
    oneofKind: 'positions',
    positions: present({ owner: props.target, after, limit: PAGE_SIZE }),
  });
function show(page: model.PhysicalView) {
  view.value = page;
  follow(page.positions, (position, chosen) => key(position.target) === key(chosen.target));
}
/** `trail` holds the cursors of the pages up to the one to read. */
function load(trail: (string | undefined)[]) {
  return exclusively(async () => {
    show(await readPage(trail.at(-1)));
    pages.value = trail;
  });
}
function save() {
  return exclusively(async () => {
    await request({
      oneofKind: 'position',
      position: present({ ...draft.value, owner: props.target, expected: editing.value?.revision }),
    });
    edit();
    emit('changed');
    show(await readPage(pages.value.at(-1)));
  });
}
watch(opened, (shown) => {
  if (shown && !view.value) void load([undefined]);
});
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => (opened.value ? view.value?.revision : undefined),
  busy: () => busy.value,
  read: () => quietly(() => readPage(pages.value.at(-1)), show),
});
</script>

<template>
  <q-card flat bordered class="physical-positions q-my-md">
    <q-expansion-item v-model="opened" :label="$t('physicalPositions.title')">
      <div v-if="opened" class="q-pa-md q-gutter-y-md text-break">
        <p class="text-grey-8">{{ $t('physicalPositions.hint') }}</p>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <q-skeleton v-if="busy && !view" type="QToolbar" />
        <template v-if="view">
          <q-list v-if="view.positions.length" separator>
            <q-item
              v-for="position in view.positions"
              :key="key(position.target)"
              class="q-px-none"
            >
              <q-item-section>
                <div v-if="position.target">
                  <q-btn
                    v-bind="inline"
                    align="left"
                    :disable="busy"
                    :label="title(position.target) || $t('physicalPositions.nameUnavailable')"
                    @click="emit('open', position.target)"
                  />
                </div>
                <q-item-label caption class="q-px-md">{{
                  $t('physicalPositions.summary', {
                    key: position.structuralKey,
                    kind: kindName(position.componentKind),
                  })
                }}</q-item-label>
              </q-item-section>
              <q-item-section side>
                <q-btn
                  v-bind="inline"
                  :disable="busy"
                  :label="$t('physicalPositions.edit')"
                  @click="edit(position)"
                />
              </q-item-section>
            </q-item>
          </q-list>
          <div class="row q-gutter-sm">
            <q-btn
              v-if="pages.length > 1"
              v-bind="inline"
              :disable="busy"
              :label="$t('physicalPositions.previous')"
              @click="load(pages.slice(0, -1))"
            />
            <q-btn
              v-if="view.next"
              v-bind="inline"
              :disable="busy"
              :label="$t('physicalPositions.next')"
              @click="load([...pages, view.next])"
            />
            <q-btn
              v-if="editing"
              v-bind="inline"
              :disable="busy"
              :label="$t('physicalPositions.another')"
              @click="edit()"
            />
          </div>
          <q-form :key="draftNumber" class="q-gutter-y-sm" @submit="save">
            <q-input
              v-model="draft.structuralKey"
              v-bind="control"
              maxlength="128"
              :disable="busy"
              :readonly="!!editing"
              :label="$t('physicalPositions.key')"
              :placeholder="$t('physicalPositions.keyExample')"
              :rules="required"
            />
            <q-input
              v-model="draft.name"
              v-bind="control"
              maxlength="160"
              :disable="busy"
              :label="$t('physicalPositions.name')"
              :rules="required"
            />
            <q-select
              v-model="draft.componentKind"
              v-bind="control"
              emit-value
              map-options
              :disable="busy"
              :options="kindOptions"
              :label="$t('physicalPositions.kind')"
            />
            <p class="text-grey-8">{{ $t('physicalPositions.kindHint') }}</p>
            <RecordedMeanwhile
              :conflicts="conflicts"
              :label="fieldLabel"
              :text="fieldText"
              :disable="busy"
              @take="take"
            />
            <q-btn
              type="submit"
              unelevated
              rounded
              no-caps
              color="primary"
              :disable="busy"
              :label="$t(editing ? 'physicalPositions.save' : 'physicalPositions.create')"
            />
          </q-form>
        </template>
      </div>
    </q-expansion-item>
  </q-card>
</template>
