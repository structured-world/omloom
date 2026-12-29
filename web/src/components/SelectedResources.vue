<script setup lang="ts">
import { key, type AssetRef } from './api';

defineProps<{
  members: { target: AssetRef; title: string }[];
  /** The inventory changed after these resources were chosen. */
  stale: boolean;
  loading: boolean;
  exporting: boolean;
  columnCount: number;
  prefixCidr: boolean;
  /** The actions that this set of resources permits. */
  devices: boolean;
  comparable: boolean;
  segmentable: boolean;
  changeable: boolean;
}>();
type Action =
  | 'download'
  | 'fields'
  | 'refresh'
  | 'scope'
  | 'devices'
  | 'compare'
  | 'segment'
  | 'bulk'
  | 'clear';
const emit = defineEmits<{ run: [action: Action]; remove: [target: AssetRef] }>();
</script>

<template>
  <div class="selection q-pa-sm q-gutter-y-sm">
    <div class="row items-center q-gutter-sm">
      <span>{{ $t('workspace.selection.count', { count: members.length }) }}</span>
      <q-btn
        unelevated
        rounded
        no-caps
        color="primary"
        :disable="loading || exporting || stale"
        :label="$t('workspace.selection.download', { count: members.length })"
        @click="emit('run', 'download')"
      />
      <q-btn
        outline
        rounded
        no-caps
        color="primary"
        :disable="loading || exporting"
        :label="$t('workspace.selection.fields')"
        @click="emit('run', 'fields')"
      />
      <small>
        {{ $t('workspace.selection.contents', { count: columnCount })
        }}<span v-if="prefixCidr"> · {{ $t('workspace.selection.prefix') }}</span>
      </small>
    </div>
    <q-expansion-item
      dense
      dense-toggle
      :label="$t('workspace.selection.inspect', { count: members.length })"
    >
      <q-list separator class="selected-members scroll">
        <q-item v-for="member in members" :key="key(member.target)">
          <q-item-section class="text-break">
            <q-item-label>{{ member.title }}</q-item-label>
            <q-item-label caption>{{ member.target.assetId.slice(-8) }}</q-item-label>
          </q-item-section>
          <q-item-section side>
            <q-btn
              flat
              rounded
              no-caps
              color="primary"
              :label="$t('workspace.selection.remove')"
              :aria-label="
                $t('workspace.selection.removeOne', {
                  name: member.title,
                  id: member.target.assetId.slice(-8),
                })
              "
              @click="emit('remove', member.target)"
            />
          </q-item-section>
        </q-item>
      </q-list>
    </q-expansion-item>
    <div v-if="stale" role="status">
      {{ $t('workspace.selection.stale') }}
      <q-btn
        flat
        rounded
        no-caps
        color="primary"
        :disable="loading"
        :label="$t('workspace.selection.refresh')"
        @click="emit('run', 'refresh')"
      />
    </div>
    <div class="row items-center q-gutter-sm">
      <q-btn
        outline
        rounded
        no-caps
        color="primary"
        :disable="loading || stale"
        :label="$t('workspace.selection.scope')"
        @click="emit('run', 'scope')"
      />
      <q-btn
        v-if="devices"
        outline
        rounded
        no-caps
        color="primary"
        :disable="loading"
        :label="$t('workspace.selection.devices')"
        @click="emit('run', 'devices')"
      />
      <q-btn
        v-if="comparable"
        outline
        rounded
        no-caps
        color="primary"
        :disable="loading"
        :label="$t('workspace.selection.compare')"
        @click="emit('run', 'compare')"
      />
      <q-btn
        v-if="segmentable"
        outline
        rounded
        no-caps
        color="primary"
        :disable="loading"
        :label="$t('workspace.selection.segment')"
        @click="emit('run', 'segment')"
      />
      <q-btn
        v-if="changeable"
        outline
        rounded
        no-caps
        color="primary"
        :disable="loading"
        :label="$t('workspace.selection.bulk')"
        @click="emit('run', 'bulk')"
      />
      <q-btn
        flat
        rounded
        no-caps
        color="primary"
        :label="$t('workspace.selection.clear')"
        @click="emit('run', 'clear')"
      />
    </div>
  </div>
</template>
