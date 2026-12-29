<script setup lang="ts">
import { ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, model, key, identityName, AssetKind as K, type AssetRef } from './api';
import { useCurrentRead } from '@/composables/use-current-read';
import { useExclusive } from '@/composables/use-exclusive';
import { present } from '@/services/present';

const props = defineProps<{
  item: model.Item;
  working: model.WorkingContext;
  recordable: boolean;
}>();
const emit = defineEmits<{
  open: [target: AssetRef];
  edit: [subjects: model.Item[], membership?: model.SegmentMembership];
}>();
const { t } = useI18n();

const { busy, error, exclusively, quietly } = useExclusive();
const page = ref<model.SegmentMembershipPage>();

async function read(cursor?: string) {
  try {
    const targets = props.item.target ? [props.item.target] : [];
    const reply = await call(
      {
        oneofKind: 'segmentMemberships',
        segmentMemberships: model.SegmentMemberships.create(present({ targets, cursor })),
      },
      model.WorkingContext.create(present({ ...props.working, expected: undefined })),
    );
    if (reply.oneofKind !== 'segmentMembershipPage') throw Error(t('segmentPanel.unavailable'));
    return reply.segmentMembershipPage;
  } catch (e) {
    page.value = undefined;
    throw e;
  }
}
function show(next: model.SegmentMembershipPage) {
  page.value = next;
}
const load = (cursor?: string) => exclusively(async () => show(await read(cursor)));
// A cursor belongs to one revision, so a newer list starts from its first page.
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => page.value?.revision,
  busy: () => busy.value,
  read: () => quietly(read, show),
});
</script>

<template>
  <section class="q-gutter-y-sm" :aria-label="$t('segmentPanel.title')">
    <h3>{{ $t('segmentPanel.title') }}</h3>
    <p>{{ $t('segmentPanel.hint') }}</p>
    <div class="row q-gutter-sm">
      <q-btn
        outline
        rounded
        no-caps
        color="primary"
        :disable="busy"
        :label="$t(page || error ? 'segmentPanel.refresh' : 'segmentPanel.show')"
        @click="load()"
      />
      <q-btn
        v-if="recordable && item.kind === K.VIRTUAL_MACHINE"
        outline
        rounded
        no-caps
        color="primary"
        :label="$t('segmentPanel.record')"
        @click="emit('edit', [item])"
      />
    </div>
    <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
      error
    }}</q-banner>
    <template v-if="page">
      <p v-if="!page.entries.length">{{ $t('segmentPanel.empty') }}</p>
      <q-list separator :aria-label="$t('segmentPanel.projection')">
        <q-item
          v-for="(entry, i) in page.entries"
          :key="entry.relation?.relationId ?? i"
          class="q-px-none"
        >
          <q-item-section>
            <div class="row items-center q-gutter-x-xs text-break">
              <span v-if="entry.subject && key(entry.subject.target) !== key(entry.source?.target)"
                >{{ identityName(entry.subject) }} /</span
              >
              <q-btn
                v-if="entry.source?.target"
                flat
                dense
                no-caps
                color="primary"
                :label="identityName(entry.source)"
                @click="emit('open', entry.source.target)"
              />
              <span v-if="entry.source?.kind === K.VIRTUAL_MACHINE">{{
                $t('segmentPanel.interfaceUnknown')
              }}</span>
              <q-icon name="o_arrow_forward" role="img" :aria-label="$t('segmentPanel.memberOf')" />
              <q-btn
                v-if="entry.segment?.target"
                flat
                dense
                no-caps
                color="primary"
                :label="identityName(entry.segment)"
                @click="emit('open', entry.segment.target)"
              />
              <small class="text-grey-8">{{
                $t('segmentPanel.assertion', { id: entry.relation?.relationId.slice(-8) })
              }}</small>
            </div>
            <div v-if="entry.refinable && entry.subject">
              <q-btn
                flat
                dense
                no-caps
                color="primary"
                :label="$t('segmentPanel.refine')"
                @click="emit('edit', [entry.subject], entry)"
              />
            </div>
          </q-item-section>
        </q-item>
      </q-list>
      <q-btn
        v-if="page.next"
        flat
        rounded
        no-caps
        color="primary"
        :disable="busy"
        :label="$t('segmentPanel.next')"
        @click="load(page.next)"
      />
    </template>
  </section>
</template>
