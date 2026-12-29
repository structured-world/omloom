<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import NetworkEditor from './NetworkEditor.vue';
import { call, model, key, input, display, AssetKind as K } from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { useFieldErrors } from '@/composables/use-field-errors';
import { useRules, wholeNumber, type NumberInput } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{
  item: model.Item;
  working: model.WorkingContext;
  definitions: model.Definition[];
}>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();
const { within } = useRules();
// The prepared allocation was filled in elsewhere, so its refused values are named in the message.
const { refuse } = useFieldErrors(() => []);
const { busy, error, exclusively } = useExclusive(refuse);

const control = { outlined: true, dense: true };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const primary = { unelevated: true, rounded: true, noCaps: true, color: 'primary' };

const step = ref<'scope' | 'choose' | 'review'>('scope');
const allocating = ref(false);
const roots = ref(props.working.roots);
const revision = ref<bigint>();
const allocations = ref<model.Creation[]>([]);
const items = ref<model.Item[]>([]);
const next = ref<string>();
const selected = ref<model.Item | null>(null);
const interfaces = ref<model.Item[]>([]);
const interfaceNext = ref<string>();
const assigned = ref<model.Item | null>(null);
const search = ref(text(props.item, 'address'));
const interfaceSearch = ref('');
const prepared = ref<{ request: model.Network; sharing: model.SharedUse }>();
const priority = ref<NumberInput>(null);
const removing = ref(false);
if (props.working.focus) error.value = t('addressBinding.errors.focus');

function text(item: model.Item | null | undefined, name: string) {
  return input(item?.fields.find((field) => field.name === name));
}
const title = (item: model.Item) =>
  display(item.fields.find((field) => field.name === 'name')) || item.target!.assetId.slice(-8);
const allocationLabel = (item: model.Item) =>
  [title(item), text(item, 'cidr'), text(item, 'address_space')].filter(Boolean).join(' · ');
const byTarget = (item: model.Item) => key(item.target);

const configured =
  text(props.item, 'meaning') ===
  `ADDRESS_MEANING_${model.AddressMeaning[model.AddressMeaning.CONFIGURED]}`;
const vrrp = computed(() =>
  prepared.value
    ? prepared.value.sharing === model.SharedUse.VRRP
    : text(selected.value, 'sharing') === `SHARED_USE_${model.SharedUse[model.SharedUse.VRRP]}`,
);
const needsPriority = computed(
  () => !removing.value && configured && !!assigned.value && vrrp.value,
);

async function readAllocations(cursor?: string) {
  const page = await call({
    oneofKind: 'query',
    query: model.Query.create(
      present({
        roots: roots.value,
        kinds: [K.IP_ADDRESS],
        columns: ['name', 'cidr', 'address_space', 'link_scope', 'sharing'],
        search: search.value,
        cursor,
        limit: 50,
      }),
    ),
  });
  if (page.oneofKind !== 'page') throw Error(t('addressBinding.errors.allocations'));
  items.value = page.page.items;
  next.value = page.page.next;
  revision.value = page.page.revision;
  const actions = await call(
    { oneofKind: 'prepare', prepare: model.Prepare.create({ view: model.View.NETWORK }) },
    model.WorkingContext.create({ roots: roots.value }),
  );
  if (actions.oneofKind !== 'actions') throw Error(t('addressBinding.errors.actions'));
  allocations.value = actions.actions.allocations.filter(
    (allocation) => allocation.kind === K.IP_ADDRESS,
  );
  step.value = 'choose';
}
async function readInterfaces(cursor?: string) {
  const page = await call({
    oneofKind: 'query',
    query: model.Query.create(
      present({
        roots: roots.value,
        kinds: [K.INTERFACE],
        columns: ['name'],
        search: interfaceSearch.value,
        cursor,
        limit: 100,
      }),
    ),
  });
  if (page.oneofKind !== 'page') throw Error(t('addressBinding.errors.interfaces'));
  interfaces.value = page.page.items;
  interfaceNext.value = page.page.next;
  revision.value = page.page.revision;
}

const load = (cursor?: string) => exclusively(() => readAllocations(cursor));
const loadInterfaces = (cursor?: string) => exclusively(() => readInterfaces(cursor));
function widen() {
  roots.value = [];
  return load();
}
function review(
  change: {
    removing?: boolean;
    prepared?: { request: model.Network; sharing: model.SharedUse };
  } = {},
) {
  return exclusively(async () => {
    removing.value = change.removing === true;
    prepared.value = change.prepared;
    assigned.value = null;
    await readInterfaces();
    step.value = 'review';
  });
}
function allocationReviewed(
  request: model.Network,
  working: model.WorkingContext,
  sharing: model.SharedUse,
) {
  allocating.value = false;
  revision.value = working.expected;
  return review({ prepared: { request, sharing } });
}
function save() {
  return exclusively(async () => {
    await call(
      {
        oneofKind: 'address',
        address: model.Address.create(
          present({
            target: props.item.target,
            expected: props.item.revision,
            clearBinding: removing.value,
            binding: removing.value || prepared.value ? undefined : selected.value?.target,
            allocation: removing.value ? undefined : prepared.value?.request,
            interface: assigned.value?.target,
            priority: needsPriority.value ? wholeNumber(priority.value) : undefined,
          }),
        ),
      },
      model.WorkingContext.create(present({ roots: roots.value, expected: revision.value })),
    );
    emit('saved');
  });
}
function submit() {
  if (step.value === 'scope') return load();
  return step.value === 'choose' ? review() : save();
}
</script>

<template>
  <Dialog :title="$t('addressBinding.title')" @close="emit('close')">
    <q-form @submit="submit">
      <q-card-section class="q-gutter-y-md">
        <p class="text-weight-medium text-break">
          {{ $t('addressBinding.fact', { name: title(item) }) }}
        </p>
        <p class="text-grey-8">{{ $t('addressBinding.hint') }}</p>

        <p v-if="step === 'scope'">{{ $t('addressBinding.scopeHint') }}</p>

        <template v-else-if="step === 'choose'">
          <q-btn
            v-if="roots.length"
            v-bind="inline"
            :disable="busy"
            :label="$t('addressBinding.widen')"
            @click="widen"
          />
          <q-input
            v-model="search"
            v-bind="control"
            maxlength="256"
            :label="$t('addressBinding.search')"
            @keydown.enter.prevent="load()"
          >
            <template #after>
              <q-btn
                v-bind="inline"
                :disable="busy"
                :label="$t('addressBinding.find')"
                @click="load()"
              />
            </template>
          </q-input>
          <q-select
            v-model="selected"
            v-bind="control"
            clearable
            :options="items"
            :option-label="allocationLabel"
            :option-value="byTarget"
            :loading="busy"
            :label="$t('addressBinding.allocation')"
            :hint="items.length ? undefined : $t('addressBinding.none')"
          />
          <div class="row q-gutter-sm">
            <q-btn
              v-if="next"
              v-bind="inline"
              :disable="busy"
              :label="$t('addressBinding.next')"
              @click="load(next)"
            />
            <q-btn
              v-if="allocations.length"
              v-bind="inline"
              :disable="busy"
              :label="$t('addressBinding.prepare')"
              @click="allocating = true"
            />
            <q-btn
              v-bind="inline"
              color="negative"
              :disable="busy"
              :label="$t('addressBinding.reviewRemoval')"
              @click="review({ removing: true })"
            />
          </div>
        </template>

        <p v-else-if="removing">{{ $t('addressBinding.removalHint') }}</p>
        <template v-else>
          <template v-if="prepared">
            <p class="text-break">
              {{
                $t('addressBinding.prepared', {
                  name: prepared.request.name,
                  cidr: prepared.request.cidr,
                })
              }}
            </p>
            <p>{{ $t('addressBinding.together') }}</p>
          </template>
          <p v-else-if="selected" class="text-break">
            {{ $t('addressBinding.selected', { name: title(selected) }) }}
          </p>
          <template v-if="configured">
            <q-input
              v-model="interfaceSearch"
              v-bind="control"
              maxlength="256"
              :label="$t('addressBinding.interfaceSearch')"
              @keydown.enter.prevent="loadInterfaces()"
            >
              <template #after>
                <q-btn
                  v-bind="inline"
                  :disable="busy"
                  :label="$t('addressBinding.findInterfaces')"
                  @click="loadInterfaces()"
                />
              </template>
            </q-input>
            <q-select
              v-model="assigned"
              v-bind="control"
              clearable
              :options="interfaces"
              :option-label="title"
              :option-value="byTarget"
              :loading="busy"
              :label="$t('addressBinding.interface')"
              :hint="assigned ? undefined : $t('addressBinding.unassigned')"
            />
            <q-btn
              v-if="interfaceNext"
              v-bind="inline"
              :disable="busy"
              :label="$t('addressBinding.nextInterfaces')"
              @click="loadInterfaces(interfaceNext)"
            />
          </template>
          <q-input
            v-if="needsPriority"
            v-model.number="priority"
            v-bind="control"
            type="number"
            :label="$t('addressBinding.priority')"
            :rules="within(1, 255)"
            lazy-rules
          />
        </template>

        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn v-bind="inline" :label="$t('addressBinding.close')" @click="emit('close')" />
        <q-btn
          v-if="step === 'scope'"
          type="submit"
          v-bind="primary"
          :disable="busy"
          :label="$t('addressBinding.enter')"
        />
        <q-btn
          v-else-if="step === 'choose'"
          type="submit"
          v-bind="primary"
          :disable="busy || !selected"
          :label="$t('addressBinding.review')"
        />
        <template v-else>
          <q-btn
            outline
            rounded
            no-caps
            color="primary"
            :disable="busy"
            :label="$t('addressBinding.back')"
            @click="step = 'choose'"
          />
          <q-btn
            type="submit"
            v-bind="primary"
            :color="removing ? 'negative' : 'primary'"
            :disable="busy"
            :label="$t(removing ? 'addressBinding.remove' : 'addressBinding.apply')"
          />
        </template>
      </q-card-actions>
    </q-form>
  </Dialog>
  <NetworkEditor
    v-if="allocating"
    :definitions="definitions"
    :working="model.WorkingContext.create({ roots })"
    :allocations="allocations"
    :view="model.View.NETWORK"
    review-only
    @close="allocating = false"
    @reviewed="allocationReviewed"
  />
</template>
