<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import {
  AssetKind as K,
  call,
  identityName,
  key,
  model,
  requestMessage,
  type AssetRef,
} from './api';
import { sceneData } from './physical-scene-data';
import type { PhysicalSceneRenderer } from './physical-scene-renderer';
import { useCurrentRead } from '@/composables/use-current-read';
import { present } from '@/services/present';

const props = defineProps<{
  items: model.Item[];
  working: model.WorkingContext;
  focus?: model.Item | undefined;
  inactive: boolean;
}>();
const emit = defineEmits<{ open: [target: AssetRef] }>();
const { t } = useI18n();

const MAX_SUBJECTS = 128;
const PAGE_SIZE = 25;
const PHYSICAL = new Set([
  K.SITE,
  K.LOCATION,
  K.RACK,
  K.DEVICE,
  K.PORT,
  K.PHYSICAL_COMPONENT,
  K.PHYSICAL_POSITION,
  K.CABLE,
]);
const button = { rounded: true, noCaps: true, color: 'primary' };
const eligible = (item: model.Item) => PHYSICAL.has(item.kind);

const root = ref<AssetRef>();
const subjects = ref<AssetRef[]>([]);
const selected = ref<AssetRef>();
const view = shallowRef(model.PhysicalView.create());
const busy = ref(false);
const error = ref('');
const graphicsError = ref('');
const continuations = ref(new Map<string, string>());
const host = ref<HTMLElement>();
let renderer: PhysicalSceneRenderer | undefined;
let generation = 0;
let disposed = false;

const data = computed(() =>
  root.value ? sceneData(view.value, root.value) : { boxes: [], missing: [], lines: [] },
);
const cutaways = computed(
  () => new Set(data.value.boxes.filter((box) => box.cutaway).map((box) => key(box.target))),
);
const missing = computed(() => new Set(data.value.missing.map((item) => key(item.target))));

const candidates = computed(() => {
  const frame = view.value.items.find((item) => key(item.target) === key(root.value));
  const items = [...(props.focus ? [props.focus] : props.items), ...(frame ? [frame] : [])].filter(
    eligible,
  );
  return [...new Map(items.map((item) => [key(item.target), item])).values()];
});
const enclosures = computed(() =>
  candidates.value.map((item) => ({
    value: key(item.target),
    label: identityName(item),
    target: item.target,
  })),
);
const enclosure = computed(
  () => enclosures.value.find(({ value }) => value === key(root.value)) ?? null,
);

const selectedItem = computed(() =>
  view.value.items.find((item) => key(item.target) === key(selected.value)),
);
const selectionState = computed(() => {
  if (selectedItem.value?.kind === K.CABLE) return 'cable';
  return missing.value.has(key(selected.value)) ? 'missing' : 'placed';
});

function choose(target: AssetRef) {
  selected.value = target;
  renderer?.highlight(target);
}
function clearView() {
  view.value = model.PhysicalView.create();
  renderer?.update([], []);
}
async function paint() {
  await nextTick();
  if (!host.value || disposed) return;
  if (!renderer && !graphicsError.value) {
    try {
      const { PhysicalSceneRenderer } = await import('./physical-scene-renderer');
      if (disposed || !host.value) return;
      renderer ??= new PhysicalSceneRenderer(host.value, t('physicalScene.canvas'), choose, () => {
        graphicsError.value = t('physicalScene.graphics.lost');
      });
    } catch (failure) {
      graphicsError.value = t('physicalScene.graphics.unavailable', {
        reason: requestMessage(failure),
      });
    }
  }
  renderer?.update(data.value.boxes, data.value.lines);
  renderer?.highlight(selected.value);
}
async function refresh() {
  if (!subjects.value.length) return;
  const token = ++generation;
  busy.value = true;
  error.value = '';
  try {
    const working = model.WorkingContext.create({
      roots: root.value ? [root.value] : props.working.roots,
    });
    const reply = await call(
      {
        oneofKind: 'physical',
        physical: model.Physical.create({
          action: { oneofKind: 'scene', scene: { subjects: subjects.value } },
        }),
      },
      working,
    );
    if (token !== generation || disposed) return;
    if (reply.oneofKind !== 'physical') throw Error(t('physicalScene.errors.scene'));
    view.value = reply.physical;
    await paint();
  } catch (failure) {
    if (token !== generation) return;
    clearView();
    error.value = requestMessage(failure);
  } finally {
    if (token === generation) busy.value = false;
  }
}
async function expand(target: AssetRef, more = false) {
  if (busy.value) return;
  const token = ++generation;
  busy.value = true;
  error.value = '';
  try {
    const reply = await call({
      oneofKind: 'query',
      query: model.Query.create(
        present({
          view: model.View.HARDWARE,
          roots: root.value ? [root.value] : [],
          focus: target,
          levelOnly: true,
          requirePhysicalRead: true,
          limit: PAGE_SIZE,
          columns: ['name'],
          cursor: more ? continuations.value.get(key(target)) : undefined,
        }),
      ),
    });
    if (token !== generation || disposed) return;
    if (reply.oneofKind !== 'page') throw Error(t('physicalScene.errors.components'));
    const shown = new Map(subjects.value.map((subject) => [key(subject), subject]));
    for (const item of reply.page.items)
      if (item.target && eligible(item)) shown.set(key(item.target), item.target);
    if (shown.size > MAX_SUBJECTS)
      throw Error(t('physicalScene.errors.limit', { most: MAX_SUBJECTS }));
    subjects.value = [...shown.values()];
    if (reply.page.next) continuations.value.set(key(target), reply.page.next);
    else continuations.value.delete(key(target));
  } catch (failure) {
    if (token === generation && !disposed) error.value = requestMessage(failure);
    return;
  } finally {
    if (token === generation) busy.value = false;
  }
  await refresh();
}
async function setRoot(target: AssetRef | undefined) {
  generation++;
  busy.value = false;
  error.value = '';
  root.value = target;
  selected.value = target;
  subjects.value = target ? [target] : [];
  continuations.value = new Map();
  clearView();
  if (target) await expand(target);
}
function retryGraphics() {
  renderer?.dispose();
  renderer = undefined;
  graphicsError.value = '';
  void paint();
}
/** The enclosure that the page already names; a choice between several stays with the person. */
function impliedRoot() {
  if (props.focus) return eligible(props.focus) ? props.focus.target : undefined;
  if (props.working.roots.length === 1) return props.working.roots[0];
  return candidates.value.length === 1 ? candidates.value[0]?.target : undefined;
}
watch(
  [
    () => props.working.roots.map(key).join('|'),
    () => key(props.focus?.target),
    () => props.inactive,
  ],
  () => {
    if (props.inactive) {
      generation++;
      clearView();
    } else void setRoot(impliedRoot());
  },
  { immediate: true },
);
/** Finds components that the enclosure has gained, besides those already on the scene. */
function reread() {
  // A cursor belongs to one revision.
  continuations.value = new Map();
  return root.value && expand(root.value);
}
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => view.value.revision || undefined,
  busy: () => busy.value || props.inactive,
  read: reread,
});
onBeforeUnmount(() => {
  disposed = true;
  generation++;
  renderer?.dispose();
});
</script>

<template>
  <q-card
    tag="section"
    flat
    bordered
    class="physical-scene"
    :aria-label="$t('physicalScene.region')"
  >
    <q-card-section class="row items-start q-col-gutter-md">
      <div class="col-12 col-sm">
        <h2 class="text-h6 q-my-none">{{ $t('physicalScene.title') }}</h2>
        <p class="text-grey-8 q-mb-none">{{ $t('physicalScene.hint') }}</p>
      </div>
      <div class="col-auto">
        <q-btn
          v-bind="button"
          outline
          :disable="busy || !root"
          :label="$t('physicalScene.refresh')"
          @click="refresh"
        />
      </div>
    </q-card-section>
    <q-card-section class="q-gutter-y-md q-pt-none">
      <q-select
        :model-value="enclosure"
        outlined
        dense
        clearable
        :disable="busy"
        :options="enclosures"
        :label="$t('physicalScene.enclosure')"
        :hint="$t('physicalScene.chooseEnclosure')"
        @update:model-value="setRoot($event?.target)"
      />
      <p v-if="busy" role="status">{{ $t('physicalScene.loading') }}</p>
      <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
        error
      }}</q-banner>
      <q-banner
        v-if="graphicsError"
        role="alert"
        inline-actions
        rounded
        class="bg-warning text-dark"
      >
        {{ graphicsError }}
        <template #action
          ><q-btn
            flat
            rounded
            no-caps
            :label="$t('physicalScene.graphics.retry')"
            @click="retryGraphics"
        /></template>
      </q-banner>
    </q-card-section>
    <!-- The renderer owns the canvas inside this element. -->
    <div ref="host" class="scene-stage">
      <p
        v-if="!data.boxes.length && !busy"
        class="absolute-full flex flex-center text-center text-grey-8 q-pa-lg q-ma-none no-pointer-events"
      >
        {{ $t(root ? 'physicalScene.empty' : 'physicalScene.emptyRoot') }}
      </p>
    </div>
    <q-card-actions v-if="root" role="group" :aria-label="$t('physicalScene.camera.group')">
      <q-btn
        v-bind="button"
        flat
        :label="$t('physicalScene.camera.left')"
        @click="renderer?.rotate(-1)"
      />
      <q-btn
        v-bind="button"
        flat
        :label="$t('physicalScene.camera.reset')"
        @click="renderer?.reset()"
      />
      <q-btn
        v-bind="button"
        flat
        :label="$t('physicalScene.camera.right')"
        @click="renderer?.rotate(1)"
      />
    </q-card-actions>
    <q-separator />
    <q-card-section class="row q-col-gutter-lg text-break">
      <section
        v-if="selectedItem && selected"
        class="col-12 col-sm-6"
        :aria-label="$t('physicalScene.selected.region')"
      >
        <h3 class="text-subtitle1 text-weight-medium q-my-none">
          {{ identityName(selectedItem) }}
        </h3>
        <p class="text-grey-8">{{ $t(`physicalScene.selected.${selectionState}`) }}</p>
        <div class="row q-gutter-sm">
          <q-btn
            v-bind="button"
            unelevated
            :disable="busy"
            :label="$t('physicalScene.selected.open')"
            @click="emit('open', selected)"
          />
          <q-btn
            v-if="selectedItem.kind !== K.CABLE"
            v-bind="button"
            outline
            :disable="busy"
            :label="$t('physicalScene.selected.expand')"
            @click="expand(selected)"
          />
          <q-btn
            v-if="continuations.has(key(selected))"
            v-bind="button"
            outline
            :disable="busy"
            :label="$t('physicalScene.selected.more')"
            @click="expand(selected, true)"
          />
        </div>
      </section>
      <section class="col-12 col-sm" :aria-label="$t('physicalScene.list.region')">
        <h3 class="text-subtitle1 text-weight-medium q-my-none">
          {{ $t('physicalScene.list.title') }}
        </h3>
        <q-list v-if="view.items.length" dense class="scene-resources scroll">
          <q-item v-for="item in view.items" :key="key(item.target)" class="q-px-none">
            <q-item-section>
              <div class="row items-center q-gutter-x-sm">
                <q-btn
                  flat
                  dense
                  no-caps
                  color="primary"
                  :aria-pressed="key(item.target) === key(selected)"
                  :label="identityName(item)"
                  @click="item.target && choose(item.target)"
                />
                <span v-if="cutaways.has(key(item.target))" class="text-caption">{{
                  $t('physicalScene.list.cutaway')
                }}</span>
                <span v-if="missing.has(key(item.target))" class="text-caption">{{
                  $t('physicalScene.list.unknown')
                }}</span>
              </div>
            </q-item-section>
          </q-item>
        </q-list>
        <p v-if="root" class="text-grey-8 q-mt-sm">
          {{
            $t('physicalScene.list.summary', {
              envelopes: data.boxes.length,
              cables: data.lines.length,
            })
          }}
        </p>
      </section>
    </q-card-section>
  </q-card>
</template>

<style scoped>
.scene-resources {
  max-height: 240px;
}
</style>
