<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import {
  call,
  model,
  key,
  identityName,
  text,
  AssetKind,
  RelationKind,
  type AssetRef,
} from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { present } from '@/services/present';

const props = defineProps<{ target: AssetRef; working: model.WorkingContext }>();
const emit = defineEmits<{ close: []; saved: [vm: AssetRef, host: AssetRef] }>();
const { t } = useI18n();

const DRAGGED_VM = 'application/x-omloom-vm';
const primary = { unelevated: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };

const bounds = ref<AssetRef[]>(props.working.roots);
const review = ref<model.VmPlacementReview>();
const items = ref<model.Item[]>([]);
const contexts = ref<model.ItemContext[]>([]);
const next = ref<string>();
const search = ref('');
const step = ref<'choose' | 'review'>('choose');
const { busy, error, exclusively } = useExclusive();

const currentHost = computed(() => key(review.value?.currentHost?.target));
const sides = computed(() =>
  review.value
    ? [
        { title: t('vmPlacement.from'), item: review.value.currentHost },
        { title: t('vmPlacement.to'), item: review.value.destination },
      ]
    : [],
);

function name(item: model.Item | undefined) {
  return item ? identityName(item) : t('vmPlacement.none');
}
function context(expected?: bigint) {
  return model.WorkingContext.create(present({ roots: bounds.value, expected }));
}
function hostContext(item: model.Item | undefined, values: model.ItemContext[]) {
  const value = item && values.find((entry) => key(entry.target) === key(item.target));
  return value
    ? [...value.owners.map((owner) => owner.name || owner.target?.assetId), ...value.addresses]
        .filter(Boolean)
        .join(' / ')
    : '';
}
function inherited(facet: model.EffectiveResponsibility) {
  return facet.party
    ? facet.party.name || facet.party.subject
    : t(`responsibility.statuses.${model.ResponsibilityStatus[facet.status]}`);
}

async function prepare(destination?: AssetRef) {
  const reply = await call(
    {
      oneofKind: 'prepareVmPlacement',
      prepareVmPlacement: present({ vm: props.target, destination }),
    },
    context(),
  );
  if (reply.oneofKind !== 'vmPlacementReview') throw Error(t('vmPlacement.errors.review'));
  review.value = reply.vmPlacementReview;
}
async function candidates(cursor?: string) {
  const requested = search.value;
  const reply = await call({
    oneofKind: 'query',
    query: model.Query.create(
      present({
        view: model.View.VIRTUALIZATION,
        roots: bounds.value,
        kinds: [AssetKind.SOFTWARE_INSTALLATION],
        columns: ['name'],
        search: requested,
        cursor,
        limit: 20,
        includeContext: true,
        predicates: [
          {
            field: 'virtualization_role',
            value: text(
              'virtualization_role',
              `VIRTUALIZATION_ROLE_${model.VirtualizationRole[model.VirtualizationRole.HYPERVISOR]}`,
            ),
          },
        ],
      }),
    ),
  });
  if (reply.oneofKind !== 'page') throw Error(t('vmPlacement.errors.candidates'));
  // A cursor belongs to the submitted search, not to a later edit of it.
  if (search.value !== requested) return;
  items.value = reply.page.items;
  next.value = reply.page.next;
  contexts.value = reply.page.contexts;
}
function load() {
  return exclusively(async () => {
    await prepare();
    await candidates();
    step.value = 'choose';
  });
}
function find(cursor?: string) {
  return exclusively(() => candidates(cursor));
}
function widen() {
  bounds.value = [];
  return load();
}
function choose(destination: AssetRef | undefined) {
  if (!destination) return;
  return exclusively(async () => {
    await prepare(destination);
    step.value = 'review';
  });
}
function drag(event: DragEvent) {
  event.dataTransfer?.setData(DRAGGED_VM, key(props.target));
}
function drop(event: DragEvent, item: model.Item) {
  if (event.dataTransfer?.getData(DRAGGED_VM) === key(props.target)) void choose(item.target);
}
function save() {
  const value = review.value;
  const destination = value?.destination?.target;
  if (!value || !destination) return;
  return exclusively(async () => {
    const relation = value.current
      ? { ...value.current, to: destination }
      : { from: props.target, to: destination, kind: RelationKind.RUNS_ON };
    const reply = await call(
      { oneofKind: 'relation', relation: model.Relationship.create({ relation }) },
      context(value.revision),
    );
    if (reply.oneofKind !== 'mutation') throw Error(t('vmPlacement.errors.refused'));
    emit('saved', props.target, destination);
  });
}
onMounted(load);
</script>

<template>
  <Dialog :title="$t('vmPlacement.title')" @close="emit('close')">
    <q-card-section class="q-gutter-y-md text-break">
      <p>{{ $t('vmPlacement.hint') }}</p>
      <q-banner v-if="error" role="alert" rounded inline-actions class="bg-negative text-white">
        {{ error }}
        <template #action>
          <q-btn
            flat
            rounded
            no-caps
            :disable="busy"
            :label="$t('vmPlacement.refresh')"
            @click="load"
          />
        </template>
      </q-banner>
      <template v-if="review">
        <q-card
          tag="article"
          flat
          bordered
          :aria-label="$t('vmPlacement.guest')"
          :class="{ 'cursor-grab': step === 'choose' }"
          :draggable="step === 'choose' && !busy"
          @dragstart="drag"
        >
          <q-card-section>
            <strong>{{ name(review.vm) }}</strong>
            <template v-if="step === 'choose'">
              <div>{{ $t('vmPlacement.currentHost', { name: name(review.currentHost) }) }}</div>
              <div class="text-caption text-grey-8">
                {{ hostContext(review.currentHost, review.contexts) }}
              </div>
              <div class="text-caption text-grey-8">{{ $t('vmPlacement.drag') }}</div>
            </template>
          </q-card-section>
        </q-card>
        <template v-if="step === 'choose'">
          <q-input
            v-model="search"
            outlined
            dense
            type="search"
            maxlength="200"
            :label="$t('vmPlacement.search')"
            @update:model-value="next = undefined"
            @keydown.enter.prevent="find()"
          >
            <template #after>
              <q-btn
                flat
                rounded
                no-caps
                color="primary"
                :disable="busy"
                :label="$t('vmPlacement.find')"
                @click="find()"
              />
            </template>
          </q-input>
          <p class="text-grey-8">{{ $t('vmPlacement.offered') }}</p>
          <div
            role="group"
            class="row q-col-gutter-sm"
            :aria-label="$t('vmPlacement.destinations')"
          >
            <div v-for="item in items" :key="key(item.target)" class="col-12 col-sm-6">
              <q-card
                tag="article"
                flat
                bordered
                class="column full-height"
                :aria-label="$t('vmPlacement.destination', { name: name(item) })"
                @dragover.prevent
                @drop.prevent="drop($event, item)"
              >
                <q-card-section class="col">
                  <strong>{{ name(item) }}</strong>
                  <div class="text-caption text-grey-8">{{ hostContext(item, contexts) }}</div>
                  <div class="text-caption mono">{{ item.target?.assetId }}</div>
                  <div v-if="key(item.target) === currentHost" class="text-caption">
                    {{ $t('vmPlacement.current') }}
                  </div>
                </q-card-section>
                <q-card-actions>
                  <q-btn
                    v-bind="secondary"
                    :disable="busy || key(item.target) === currentHost"
                    :label="$t('vmPlacement.choose', { name: name(item) })"
                    @click="choose(item.target)"
                  />
                </q-card-actions>
              </q-card>
            </div>
          </div>
          <p v-if="!items.length && !busy">{{ $t('vmPlacement.empty') }}</p>
          <div v-if="next || bounds.length" class="row q-gutter-sm">
            <q-btn
              v-if="next"
              v-bind="secondary"
              :disable="busy"
              :label="$t('vmPlacement.next')"
              @click="find(next)"
            />
            <q-btn
              v-if="bounds.length"
              v-bind="secondary"
              :disable="busy"
              :label="$t('vmPlacement.widen')"
              @click="widen"
            />
          </div>
        </template>
        <template v-else>
          <div class="row q-col-gutter-sm">
            <div v-for="side in sides" :key="side.title" class="col-12 col-sm-6">
              <q-card flat bordered class="full-height">
                <q-card-section>
                  <h3>{{ side.title }}</h3>
                  <strong>{{ name(side.item) }}</strong>
                  <div class="text-caption text-grey-8">
                    {{ hostContext(side.item, review.contexts) }}
                  </div>
                  <div class="text-caption mono">{{ side.item?.target?.assetId }}</div>
                </q-card-section>
              </q-card>
            </div>
          </div>
          <p>{{ $t('vmPlacement.kept') }}</p>
          <section
            v-if="review.invalidatedInheritance.length"
            :aria-label="$t('vmPlacement.inheritance.region')"
          >
            <h3>{{ $t('vmPlacement.inheritance.title') }}</h3>
            <p>{{ $t('vmPlacement.inheritance.hint') }}</p>
            <q-list separator>
              <q-item
                v-for="facet in review.invalidatedInheritance"
                :key="facet.facet"
                class="q-px-none"
              >
                <q-item-section>
                  <q-item-label caption>{{
                    $t(`responsibility.facets.${model.ResponsibilityFacet[facet.facet]}`)
                  }}</q-item-label>
                  <q-item-label>{{ inherited(facet) }}</q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
          </section>
          <p>{{ $t('vmPlacement.notInferred') }}</p>
        </template>
      </template>
      <template v-else-if="busy">
        <q-skeleton height="96px" />
        <q-skeleton type="QInput" />
        <q-skeleton v-for="row in 2" :key="row" height="120px" />
      </template>
    </q-card-section>
    <q-card-actions v-if="review && step === 'review'" align="right">
      <q-btn
        v-bind="secondary"
        :disable="busy"
        :label="$t('vmPlacement.back')"
        @click="step = 'choose'"
      />
      <q-btn
        v-bind="secondary"
        :disable="busy"
        :label="$t('vmPlacement.refreshReview')"
        @click="choose(review.destination?.target)"
      />
      <q-btn
        v-bind="primary"
        :disable="busy || !review.destination || currentHost === key(review.destination.target)"
        :label="$t('vmPlacement.save')"
        @click="save"
      />
    </q-card-actions>
  </Dialog>
</template>
