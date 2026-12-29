<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import {
  AssetKind as K,
  call,
  display,
  identityName,
  input,
  key,
  model,
  requestMessage,
  text,
  type AssetRef,
} from './api';
import { AssetLifecycle } from '../generated/omloom/v1/contracts';
import { useFieldErrors } from '@/composables/use-field-errors';
import { provenNotCommitted } from '@/services/mutation-outcome';
import { present } from '@/services/present';

const props = defineProps<{ anchor: model.Item }>();
const emit = defineEmits<{
  close: [];
  saved: [workload: AssetRef, instance: AssetRef];
  inspect: [workload: AssetRef];
}>();
const { t } = useI18n();

const MAX_CONSECUTIVE = 128;
const HISTORICAL = [AssetLifecycle.RETIRED, AssetLifecycle.DISPOSED].map(
  (value) => `ASSET_LIFECYCLE_${AssetLifecycle[value]}`,
);
const primary = { unelevated: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };

const source = ref(props.anchor.target);
const review = ref<model.ContainerRecordingReview>();
const workload = ref<AssetRef>();
const runtime = ref<AssetRef>();
const existing = ref<AssetRef>();
const name = ref('');
const objectId = ref('');
const created = ref('');
const image = ref('');
const retired = ref(false);
const busy = ref(false);
const error = ref('');
const status = ref('');
const choice = ref<'workload' | 'runtime'>();
const search = ref('');
const options = ref(model.Page.create());
const recordedCount = ref(0);
const lastRecorded = ref<{ workload: AssetRef; instance: AssetRef }>();
const { fieldErrors, refuse, clear } = useFieldErrors(() => [
  'name',
  'runtime_object_id',
  'runtime_lifetime',
  'image_digest',
]);

const control = computed(() => ({ outlined: true, dense: true, disable: busy.value }));
const refusal = (field: string) => ({
  error: !!fieldErrors.value[field],
  errorMessage: fieldErrors.value[field],
});
const title = computed(() =>
  t(
    review.value?.old ? 'containerRecording.title.recreation' : 'containerRecording.title.instance',
  ),
);
const sameInstance = computed(
  () => !!review.value?.old && key(review.value.old.target) === key(review.value.existing?.target),
);
const existingLifecycle = computed(() =>
  review.value?.existing?.fields.find((field) => field.name === 'lifecycle'),
);
const historicalInstance = computed(() => HISTORICAL.includes(input(existingLifecycle.value)));
// A complete runtime identity can discover an existing instance before any new name is entered.
const identified = computed(
  () =>
    !!existing.value || !!name.value.trim() || (!!objectId.value.trim() && !!created.value.trim()),
);
const recordable = computed(
  () =>
    !!review.value &&
    !!workload.value &&
    !!runtime.value &&
    identified.value &&
    !sameInstance.value &&
    !historicalInstance.value,
);
const usesExisting = computed({
  get: () => !!existing.value,
  set: (value: boolean) => {
    existing.value = value ? review.value?.existing?.target : undefined;
  },
});
const nameOf = (item?: model.Item) =>
  item ? identityName(item) : t('containerRecording.notEstablished');

let active = true;
onBeforeUnmount(() => {
  active = false;
});

const fields = () =>
  Object.entries({
    name: name.value,
    runtime_object_id: objectId.value,
    runtime_lifetime: created.value,
    image_digest: image.value,
  })
    .filter(([, value]) => value)
    .map(([field, value]) => text(field, value));
const request = () =>
  model.ContainerRecording.create(
    present({
      source: source.value,
      workload: workload.value,
      runtime: runtime.value,
      existing: existing.value,
      fields: fields(),
      retireOld: retired.value,
    }),
  );
// Referenced peers are explicitly selected for this command. Navigation scope stays unchanged.
const context = (revision?: bigint) =>
  model.WorkingContext.create(
    present({
      roots: [source.value, workload.value, runtime.value, existing.value].filter(
        (value): value is AssetRef => !!value,
      ),
      expected: revision,
    }),
  );

async function prepare() {
  const result = await call(
    { oneofKind: 'prepareContainerRecording', prepareContainerRecording: request() },
    context(),
  );
  if (result.oneofKind !== 'containerRecordingReview')
    throw Error(t('containerRecording.errors.context'));
  review.value = result.containerRecordingReview;
  workload.value = review.value.workload?.target;
  runtime.value = review.value.runtime?.target;
  if (key(existing.value) !== key(review.value.existing?.target)) existing.value = undefined;
  if (!review.value.retireAllowed) retired.value = false;
}
async function refresh() {
  busy.value = true;
  error.value = '';
  try {
    await prepare();
  } catch (failure) {
    error.value = refuse(failure);
  } finally {
    busy.value = false;
  }
}

async function find(cursor?: string) {
  busy.value = true;
  error.value = '';
  const container = 'INSTALLATION_KIND_CONTAINER_RUNTIME';
  const scope =
    choice.value === 'runtime'
      ? {
          kinds: [K.SOFTWARE_INSTALLATION],
          predicates: [{ field: 'installation_kind', value: text('installation_kind', container) }],
        }
      : { kinds: [K.WORKLOAD] };
  try {
    const result = await call({
      oneofKind: 'query',
      query: model.Query.create(
        present({ ...scope, columns: ['name'], search: search.value, limit: 25, cursor }),
      ),
    });
    if (result.oneofKind !== 'page') throw Error(t('containerRecording.errors.choices'));
    options.value = result.page;
  } catch (failure) {
    error.value = requestMessage(failure);
  } finally {
    busy.value = false;
  }
}
function startChoice(kind: 'workload' | 'runtime') {
  choice.value = kind;
  search.value = '';
  options.value = model.Page.create();
  void find();
}
async function choose(item: model.Item) {
  if (choice.value === 'runtime') runtime.value = item.target;
  else workload.value = item.target;
  existing.value = undefined;
  choice.value = undefined;
  await refresh();
}

function edited(field: string) {
  clear(field);
  existing.value = undefined;
  if (review.value) delete review.value.existing;
}
function clearFacts() {
  name.value = '';
  objectId.value = '';
  created.value = '';
  image.value = '';
  retired.value = false;
  existing.value = undefined;
}
function close() {
  if (lastRecorded.value) emit('saved', lastRecorded.value.workload, lastRecorded.value.instance);
  else emit('close');
}

/** Says why the reviewed instance cannot be recorded as entered. */
function problem(previous: bigint): string | undefined {
  if (review.value?.revision !== previous) return t('containerRecording.errors.changed');
  if (sameInstance.value) return t('containerRecording.errors.same');
  if (historicalInstance.value) return t('containerRecording.errors.historical');
  if (review.value.existing && !existing.value) return t('containerRecording.errors.existing');
  if (!workload.value || !runtime.value) return t('containerRecording.errors.selection');
  return undefined;
}
async function record(expected: bigint): Promise<AssetRef> {
  const result = await call(
    { oneofKind: 'recordContainer', recordContainer: request() },
    context(expected),
  );
  if (result.oneofKind !== 'mutation' || !result.mutation.targets[0])
    throw Error(t('containerRecording.errors.result'));
  return result.mutation.targets[0];
}
/** Reads what is recorded now; only a proven refusal keeps the entered facts. */
async function reviewAfter(failure: unknown) {
  const rejected = provenNotCommitted(failure);
  if (!rejected) clearFacts();
  review.value = undefined;
  try {
    await prepare();
  } catch (refreshFailure) {
    error.value = refuse(refreshFailure);
    return;
  }
  error.value = rejected ? refuse(failure) : t('containerRecording.errors.interrupted');
}
async function save(next: boolean) {
  if (!review.value || busy.value) return;
  busy.value = true;
  error.value = '';
  status.value = '';
  fieldErrors.value = {};
  const previous = review.value.revision;
  try {
    await prepare();
    if (!active) return;
    error.value = problem(previous) ?? '';
    if (error.value || !workload.value) return;
    if (!existing.value && !name.value.trim()) {
      fieldErrors.value = { name: t('containerRecording.errors.name') };
      return;
    }
    const selectedWorkload = workload.value;
    let instance: AssetRef;
    try {
      instance = await record(review.value.revision);
    } catch (failure) {
      if (active) await reviewAfter(failure);
      return;
    }
    if (!active) return;
    lastRecorded.value = { workload: selectedWorkload, instance };
    if (!next || recordedCount.value + 1 >= MAX_CONSECUTIVE) {
      emit('saved', selectedWorkload, instance);
      return;
    }
    source.value = selectedWorkload;
    clearFacts();
    review.value = undefined;
    try {
      await prepare();
    } catch (failure) {
      error.value = t('containerRecording.errors.next', { reason: requestMessage(failure) });
      return;
    }
    if (!active) return;
    recordedCount.value++;
    status.value = t('containerRecording.recorded');
  } catch (failure) {
    error.value = refuse(failure);
  } finally {
    busy.value = false;
  }
}
onMounted(refresh);
</script>

<template>
  <Dialog :title="title" :dismissible="!busy" @close="close">
    <q-form @submit="save(false)">
      <q-card-section class="q-gutter-y-md">
        <p v-if="status" role="status">{{ status }}</p>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>

        <section
          v-if="review?.recentRecordings.length"
          :aria-label="$t('containerRecording.recent.title')"
        >
          <h3>{{ $t('containerRecording.recent.title') }}</h3>
          <q-list bordered separator class="rounded-borders">
            <q-item v-for="item in review.recentRecordings" :key="key(item.target)">
              <q-item-section class="text-break">{{ identityName(item) }}</q-item-section>
              <q-item-section side>
                <q-btn
                  v-bind="inline"
                  :disable="busy || !workload"
                  :label="$t('containerRecording.recent.open')"
                  @click="item.target && workload && emit('saved', workload, item.target)"
                />
              </q-item-section>
            </q-item>
          </q-list>
        </section>
        <div v-if="!review && !busy">
          <q-btn v-bind="secondary" :label="$t('containerRecording.refresh')" @click="refresh" />
        </div>

        <section :aria-label="$t('containerRecording.context.title')">
          <h3>{{ $t('containerRecording.context.title') }}</h3>
          <q-list bordered separator class="rounded-borders">
            <q-item>
              <q-item-section>
                <q-item-label caption>{{ $t('containerRecording.context.workload') }}</q-item-label>
                <q-item-label class="text-break"
                  ><q-skeleton v-if="!review && busy" type="text" width="50%" /><template v-else>{{
                    nameOf(review?.workload)
                  }}</template></q-item-label
                >
              </q-item-section>
              <q-item-section v-if="!review?.workload" side>
                <q-btn
                  v-bind="inline"
                  :disable="busy"
                  :label="$t('containerRecording.choose.workload')"
                  @click="startChoice('workload')"
                />
              </q-item-section>
            </q-item>
            <q-item>
              <q-item-section>
                <q-item-label caption>{{ $t('containerRecording.context.runtime') }}</q-item-label>
                <q-item-label class="text-break"
                  ><q-skeleton v-if="!review && busy" type="text" width="50%" /><template v-else>{{
                    nameOf(review?.runtime)
                  }}</template></q-item-label
                >
              </q-item-section>
              <q-item-section side>
                <q-btn
                  v-bind="inline"
                  :disable="busy"
                  :label="
                    $t(
                      review?.runtime
                        ? 'containerRecording.choose.changeRuntime'
                        : 'containerRecording.choose.runtime',
                    )
                  "
                  @click="startChoice('runtime')"
                />
              </q-item-section>
            </q-item>
            <q-item v-if="review?.old">
              <q-item-section>
                <q-item-label caption>{{ $t('containerRecording.context.former') }}</q-item-label>
                <q-item-label class="text-break">{{ nameOf(review.old) }}</q-item-label>
              </q-item-section>
            </q-item>
          </q-list>
        </section>

        <q-card v-if="choice" flat bordered>
          <q-card-section class="q-gutter-y-md">
            <q-input
              v-model="search"
              v-bind="control"
              maxlength="256"
              :label="$t(`containerRecording.choose.find.${choice}`)"
              @keydown.enter.prevent="find()"
            >
              <template #after
                ><q-btn
                  v-bind="inline"
                  :disable="busy"
                  :label="$t('containerRecording.choose.search')"
                  @click="find()"
              /></template>
            </q-input>
            <q-list v-if="options.items.length" separator>
              <q-item v-for="item in options.items" :key="key(item.target)" class="q-px-none">
                <q-item-section>
                  <q-btn
                    v-bind="inline"
                    align="left"
                    :disable="busy"
                    :label="$t('containerRecording.choose.use', { name: identityName(item) })"
                    @click="choose(item)"
                  />
                </q-item-section>
                <q-item-section side>{{ item.target?.assetId.slice(-8) }}</q-item-section>
              </q-item>
            </q-list>
            <p v-else-if="!busy">{{ $t('containerRecording.choose.none') }}</p>
            <div class="row q-gutter-sm">
              <q-btn
                v-if="options.next"
                v-bind="secondary"
                :disable="busy"
                :label="$t('containerRecording.choose.more')"
                @click="find(options.next)"
              />
              <q-btn
                v-bind="inline"
                :disable="busy"
                :label="$t('containerRecording.choose.cancel')"
                @click="choice = undefined"
              />
            </div>
          </q-card-section>
        </q-card>

        <section class="q-gutter-y-md" :aria-label="$t('containerRecording.instance.title')">
          <h3>{{ $t('containerRecording.instance.title') }}</h3>
          <q-input
            v-model="name"
            v-bind="{ ...control, ...refusal('name') }"
            maxlength="160"
            :label="$t('containerRecording.instance.name')"
            @update:model-value="edited('name')"
          />
          <q-input
            v-model="objectId"
            v-bind="{ ...control, ...refusal('runtime_object_id') }"
            maxlength="256"
            :label="$t('containerRecording.instance.objectId')"
            @update:model-value="edited('runtime_object_id')"
          />
          <q-input
            v-model="created"
            v-bind="{ ...control, ...refusal('runtime_lifetime') }"
            maxlength="256"
            :label="$t('containerRecording.instance.created')"
            @update:model-value="edited('runtime_lifetime')"
          />
          <q-input
            v-model="image"
            v-bind="{ ...control, ...refusal('image_digest') }"
            maxlength="71"
            :label="$t('containerRecording.instance.image')"
            @update:model-value="edited('image_digest')"
          />
          <p v-if="!objectId || !created" class="text-grey-8">
            {{ $t('containerRecording.instance.incomplete') }}
          </p>
          <q-checkbox
            v-if="review?.retireAllowed"
            v-model="retired"
            :disable="busy"
            :label="$t('containerRecording.instance.retire')"
          />
          <q-card v-if="review?.existing" flat bordered>
            <q-item>
              <q-item-section>
                <q-item-label caption>{{ $t('containerRecording.existing.title') }}</q-item-label>
                <q-item-label class="text-break">{{ nameOf(review.existing) }}</q-item-label>
                <q-item-label caption>{{ review.existing.target?.assetId.slice(-8) }}</q-item-label>
                <q-item-label>{{
                  $t('containerRecording.existing.lifecycle', {
                    lifecycle:
                      display(existingLifecycle) || $t('containerRecording.notEstablished'),
                  })
                }}</q-item-label>
              </q-item-section>
            </q-item>
            <q-card-section class="q-pt-none">
              <q-btn
                v-if="historicalInstance && review.existing.target"
                v-bind="secondary"
                :label="$t('containerRecording.existing.open')"
                @click="emit('inspect', review.existing.target)"
              />
              <q-checkbox
                v-else-if="!sameInstance"
                v-model="usesExisting"
                :disable="busy"
                :label="$t('containerRecording.existing.use')"
              />
            </q-card-section>
          </q-card>
        </section>

        <section :aria-label="$t('containerRecording.summary.region')">
          <h3>{{ $t('containerRecording.summary.title') }}</h3>
          <p v-if="historicalInstance">{{ $t('containerRecording.summary.historical') }}</p>
          <template v-else>
            <p class="text-break">
              {{
                $t(
                  existing
                    ? 'containerRecording.summary.bind'
                    : 'containerRecording.summary.create',
                  { workload: nameOf(review?.workload), runtime: nameOf(review?.runtime) },
                )
              }}
            </p>
            <p>
              {{
                $t(
                  retired ? 'containerRecording.summary.retire' : 'containerRecording.summary.keep',
                )
              }}
            </p>
          </template>
          <p class="text-grey-8">{{ $t('containerRecording.summary.hint') }}</p>
        </section>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-bind="inline"
          :disable="busy"
          :label="$t(lastRecorded ? 'containerRecording.finish' : 'containerRecording.cancel')"
          @click="close"
        />
        <q-btn
          v-bind="secondary"
          :disable="busy || !recordable"
          :label="$t('containerRecording.next')"
          @click="save(true)"
        />
        <q-btn
          v-bind="primary"
          type="submit"
          :disable="busy || !recordable"
          :label="$t('containerRecording.save')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
